use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    metapelite::{self, coupled},
    packs::Pack,
    project::{self, study},
    uq::Range,
};

pub(in crate::uq) struct Coupled<'a> {
    request: Value,
    installed: &'a [&'a Pack],
    samples: Vec<Sample<'a>>,
    frames_per_run: usize,
}

enum Sample<'a> {
    PeakTemperature,
    PeakPressure,
    ExtractedMelt,
    PhaseMode { phase: &'a str, solid_volume: bool },
    CoolingAge(&'a Value),
}

impl<'a> Coupled<'a> {
    pub(super) fn read(model: &'a Value, installed: &'a [&'a Pack]) -> Result<Self, String> {
        fields(
            model,
            "coupled forward model",
            &["kind", "project", "fixed_changes", "samples"],
        )?;
        let saved = field(model, "project")?;
        let setup = field(saved, "setup")?;
        if label(field(setup, "experiment")?, "format")? != coupled::FORMAT {
            return Err("Use a saved coupled transect project.".into());
        }
        let mut samples = Vec::new();
        for row in list(field(model, "samples")?, "coupled observations", 1, 64)? {
            let quantity = label(row, "quantity")?;
            let sample = match quantity {
                "peak_temperature_c" => Sample::PeakTemperature,
                "peak_pressure_gpa" => Sample::PeakPressure,
                "extracted_melt_kg" => Sample::ExtractedMelt,
                "mode_wt_percent" | "mode_solid_vol_percent" => Sample::PhaseMode {
                    phase: label(row, "phase")?,
                    solid_volume: quantity == "mode_solid_vol_percent",
                },
                "cooling_age_ma" => {
                    let diffusion = field(row, "diffusion")?;
                    if diffusion.get("history").is_some()
                        || study::text(diffusion, "mode") != Some("daughter-growth")
                    {
                        return Err(
                            "Use a daughter-growth setup with the modeled temperature history."
                                .into(),
                        );
                    }
                    Sample::CoolingAge(diffusion)
                }
                _ => return Err(format!("Unknown coupled observable {quantity}.")),
            };
            let allowed: &[&str] = match sample {
                Sample::PhaseMode { .. } => &["quantity", "phase"],
                Sample::CoolingAge(_) => &["quantity", "diffusion"],
                _ => &["quantity"],
            };
            fields(row, "coupled observation", allowed)?;
            samples.push(sample);
        }
        let checked = project::reopen(saved, installed)?;
        let simulation = field(&checked, "simulation")?;
        let mut request = project::bound_experiment(setup, installed)?;
        let Value::Object(request_object) = &mut request else {
            return Err("Expected a coupled experiment object.".into());
        };
        request_object.insert(
            metapelite::METHOD_FIELD.into(),
            field(simulation, metapelite::METHOD_FIELD)?.clone(),
        );
        if let Some(changes) = model.get("fixed_changes") {
            let Value::Object(changes) = changes else {
                return Err("Supply a fixed_changes object.".into());
            };
            for (key, value) in changes {
                let trial = value
                    .number()
                    .ok_or("Use numerical coupled model changes.")?;
                change(&mut request, key, trial)?;
            }
        }
        Ok(Self {
            request,
            installed,
            samples,
            frames_per_run: study::rows(simulation, "frames").len(),
        })
    }

    pub(super) fn domain(&self, key: &str) -> Result<Range, String> {
        domain(&self.request, key)
    }

    pub(super) fn budget(&self, evaluations: usize) -> Result<(), String> {
        if self.frames_per_run.saturating_mul(evaluations) > 24_000 {
            return Err("The coupled study exceeds 24,000 equilibrium frames. Reduce the sample count or use a verified project with a shorter trajectory.".into());
        }
        Ok(())
    }

    pub(super) fn observation_count(&self) -> usize {
        self.samples.len()
    }

    pub(super) fn observable(&self, index: usize) -> (&'static str, &'static str) {
        match self.samples[index] {
            Sample::PeakTemperature => ("peak_temperature", "°C"),
            Sample::PeakPressure => ("peak_pressure", "GPa"),
            Sample::ExtractedMelt => ("extracted_melt", "kg / initial kg"),
            Sample::PhaseMode {
                solid_volume: true, ..
            } => ("peak_phase_mode", "solid vol%"),
            Sample::PhaseMode { .. } => ("peak_phase_mode", "wt%"),
            Sample::CoolingAge(_) => ("cooling_age", "Ma"),
        }
    }

    pub(super) fn predict(&self, keys: &[&str], values: &[f64]) -> Result<Vec<f64>, String> {
        let mut request = self.request.clone();
        for (&key, &value) in keys.iter().zip(values) {
            change(&mut request, key, value)?;
        }
        let simulation = crate::experiment::run(&request, self.installed.iter().copied())?;
        let frames = study::rows(&simulation, "frames");
        let peak = frames
            .iter()
            .rev()
            .max_by(|a, b| {
                a.get("temperature_c")
                    .and_then(Value::number)
                    .unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(
                        &b.get("temperature_c")
                            .and_then(Value::number)
                            .unwrap_or(f64::NEG_INFINITY),
                    )
            })
            .ok_or("Missing the coupled temperature history.")?;
        self.samples
            .iter()
            .map(|sample| match sample {
                Sample::PeakTemperature => number(peak, "temperature_c"),
                Sample::PeakPressure => frames.iter().try_fold(0.0_f64, |max, frame| {
                    Ok(max.max(number(frame, "pressure_gpa")?))
                }),
                Sample::ExtractedMelt => number(
                    field(
                        frames.last().ok_or("Missing final frame.")?,
                        "inventory_after_extraction",
                    )?,
                    "total_extracted_melt_kg",
                ),
                Sample::PhaseMode {
                    phase,
                    solid_volume,
                } => {
                    let name = if *solid_volume {
                        "solid_vol_percent"
                    } else {
                        "wt_percent"
                    };
                    study::rows(peak, "phases")
                        .iter()
                        .find(|row| study::text(row, "code") == Some(phase))
                        .map_or(Ok(0.0), |row| number(row, name))
                }
                Sample::CoolingAge(diffusion) => {
                    study::age_prediction(diffusion, frames).map(|(age, _)| age)
                }
            })
            .collect()
    }
}

fn oxides(request: &Value) -> Result<&Value, String> {
    field(field(request, "bulk")?, "oxides_wt_percent")
}

fn domain(request: &Value, key: &str) -> Result<Range, String> {
    if let Some(oxide) = key.strip_prefix("assay_oxide:") {
        let original = number(oxides(request)?, oxide)?;
        return Ok(Range {
            low: -original,
            high: 100.0 - original,
        });
    }
    let parameter = study::sensitivity(key)?;
    Ok(Range {
        low: parameter.min,
        high: parameter.max,
    })
}

fn change(request: &mut Value, key: &str, value: f64) -> Result<(), String> {
    if !domain(request, key)?.contains(value) {
        return Err(format!("{key} is outside the coupled model domain."));
    }
    let Value::Object(experiment) = request else {
        return Err("Missing a coupled experiment.".into());
    };
    if let Some(oxide) = key.strip_prefix("assay_oxide:") {
        let Some(Value::Object(bulk)) = experiment.get_mut("bulk") else {
            return Err("Missing the selected whole-rock assay.".into());
        };
        let Some(Value::Object(weights)) = bulk.get_mut("oxides_wt_percent") else {
            return Err("Missing the measured whole-rock oxide weights.".into());
        };
        let prior = weights
            .get(oxide)
            .and_then(Value::number)
            .ok_or("Missing measured oxide.")?;
        weights.insert(oxide.into(), (prior + value).into());
    } else {
        let parameter = study::sensitivity(key)?;
        let Some(Value::Object(section)) = experiment.get_mut(parameter.section) else {
            return Err(format!("Missing {} inputs.", parameter.section));
        };
        section.insert(key.into(), value.into());
    }
    Ok(())
}
