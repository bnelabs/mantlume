//! Versioned Earth age context from the International Chronostratigraphic Chart.

use crate::experiment::{field, label, list, number};
use crate::json::{self, Value};
use std::sync::OnceLock;

const DATA: &str = include_str!("../assets/earth-timescale-ics-2026-06.json");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rank {
    SuperEon,
    Eon,
    Era,
    Period,
    SubPeriod,
    Epoch,
    Age,
}

impl Rank {
    fn read(value: &str) -> Result<Self, String> {
        match value {
            "Super-Eon" => Ok(Self::SuperEon),
            "Eon" => Ok(Self::Eon),
            "Era" => Ok(Self::Era),
            "Period" => Ok(Self::Period),
            "Sub-Period" => Ok(Self::SubPeriod),
            "Epoch" => Ok(Self::Epoch),
            "Age" => Ok(Self::Age),
            _ => Err(format!("Unknown timescale rank {value}.")),
        }
    }
}

pub(crate) struct Boundary {
    pub(crate) age_ma: f64,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) margin_ma: Option<f64>,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) approximate: bool,
}

impl Boundary {
    fn read(value: &Value) -> Result<Self, String> {
        Ok(Self {
            age_ma: number(value, "age_ma")?,
            #[cfg(any(target_os = "macos", test))]
            margin_ma: value.get("margin_ma").and_then(Value::number),
            #[cfg(any(target_os = "macos", test))]
            approximate: value.get("note").and_then(Value::text) == Some("uncertain"),
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn display(&self) -> String {
        let prefix = if self.approximate { "≈" } else { "" };
        let margin = self
            .margin_ma
            .map_or(String::new(), |ma| format!(" ± {ma}"));
        format!("{prefix}{}{margin}", self.age_ma)
    }
}

pub(crate) struct Unit {
    id: String,
    parent: Option<String>,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) name: String,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) rank: Rank,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) rgb: [u8; 3],
    pub(crate) older: Boundary,
    pub(crate) younger: Boundary,
    record: Value,
}

impl Unit {
    fn read(record: &Value) -> Result<Self, String> {
        // Validate the original values on every platform. Only the native view needs a decoded copy.
        let _name = label(record, "name")?;
        let _rank = Rank::read(label(record, "rank")?)?;
        let color = label(record, "color")?;
        let _color = u32::from_str_radix(color.strip_prefix('#').unwrap_or(color), 16)
            .map_err(|error| format!("Invalid timescale color: {error}"))?;
        Ok(Self {
            id: label(record, "id")?.into(),
            parent: record
                .get("parent")
                .and_then(Value::text)
                .map(str::to_owned),
            #[cfg(any(target_os = "macos", test))]
            name: _name.into(),
            #[cfg(any(target_os = "macos", test))]
            rank: _rank,
            #[cfg(any(target_os = "macos", test))]
            rgb: [(_color >> 16) as u8, (_color >> 8) as u8, _color as u8],
            older: Boundary::read(field(record, "older")?)?,
            younger: Boundary::read(field(record, "younger")?)?,
            record: record.clone(),
        })
    }

    fn contains(&self, age_ma: f64) -> bool {
        age_ma <= self.older.age_ma
            && (age_ma > self.younger.age_ma || (age_ma == 0.0 && self.younger.age_ma == 0.0))
    }
}

pub(crate) struct Chart {
    pub(crate) units: Vec<Unit>,
    pub(crate) oldest_ma: f64,
    source: Value,
}

impl Chart {
    fn read() -> Result<Self, String> {
        let data = json::parse(DATA)?;
        let units = list(field(&data, "units")?, "Earth time units", 1, 300)?
            .iter()
            .map(Unit::read)
            .collect::<Result<Vec<_>, _>>()?;
        let oldest_ma = units
            .iter()
            .map(|unit| unit.older.age_ma)
            .fold(0.0, f64::max);
        Ok(Self {
            units,
            oldest_ma,
            source: field(&data, "source")?.clone(),
        })
    }

    pub(crate) fn edition(&self) -> &str {
        self.source
            .get("edition")
            .and_then(Value::text)
            .expect("bundled chart edition")
    }

    pub(crate) fn context(&self, age_ma: f64) -> Vec<&Unit> {
        let mut parent = None;
        let mut context = Vec::new();
        loop {
            let mut siblings = self
                .units
                .iter()
                .filter(|unit| unit.parent.as_deref() == parent && unit.contains(age_ma));
            let Some(unit) = siblings.next() else { break };
            if siblings.next().is_some() {
                break;
            }
            context.push(unit);
            parent = Some(unit.id.as_str());
        }
        context
    }

    pub(crate) fn report(&self, age_ma: Option<f64>) -> Result<Value, String> {
        let mut fields = std::collections::BTreeMap::from([
            ("format".into(), "mantlume-earth-timescale/1".into()),
            ("source".into(), self.source.clone()),
        ]);
        let (key, units) = if let Some(age_ma) = age_ma {
            if !(0.0..=self.oldest_ma).contains(&age_ma) {
                return Err(format!(
                    "Use an Earth age in Ma between 0 and {}.",
                    self.oldest_ma
                ));
            }
            fields.insert("age_ma".into(), age_ma.into());
            (
                "context",
                self.context(age_ma)
                    .into_iter()
                    .map(|unit| unit.record.clone())
                    .collect(),
            )
        } else {
            (
                "units",
                self.units.iter().map(|unit| unit.record.clone()).collect(),
            )
        };
        fields.insert(key.into(), Value::Array(units));
        Ok(Value::Object(fields))
    }
}

pub(crate) fn chart() -> &'static Chart {
    static CHART: OnceLock<Chart> = OnceLock::new();
    CHART.get_or_init(|| Chart::read().expect("valid bundled Earth timescale"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_age_and_published_boundaries_use_the_pinned_hierarchy() {
        let chart = chart();
        let last = |age| chart.context(age).last().copied().unwrap();
        assert_eq!(chart.edition(), "2026-06");
        assert_eq!(chart.units.len(), 179);
        assert_eq!(last(1061.0).name, "Stenian");
        assert_eq!(last(1006.0).name, "Stenian");
        assert_eq!(last(1000.0).name, "Tonian");
        assert!(last(1000.0).younger.approximate);
        assert_eq!(last(247.0).name, "Anisian");
        assert_eq!(last(259.857).older.margin_ma, Some(0.084));
        assert_eq!(last(23.035).name, "Miocene");
        let current = last(0.0);
        assert_eq!(current.name, "Meghalayan");
        assert!(current.rank == Rank::Age);
        assert_eq!(current.rgb, [0xfd, 0xed, 0xec]);
        assert_eq!(last(4567.0).name, "Hadean");
        assert!(chart.report(Some(4567.001)).is_err());
    }
}
