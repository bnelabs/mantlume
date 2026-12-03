use super::{Inventory, bounded};
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::metapelite::solver::Solution;
use crate::metapelite::thermo::{Calibration, Composition, Proportions, State};
use crate::metapelite::{OXYGEN, Point};
use crate::scalar_math::ScalarMath;

pub(super) const MODEL: &str = "burial-column-equilibrium-extraction/v3";
pub(super) const THERMAL_METHOD: &str = "column-backward-euler-upwind-enthalpy/v2";
pub(super) const PHASE_ENTHALPY_METHOD: &str = "metapelite-gibbs-temperature-derivative/v1";

struct ThermalCoupling {
    reaction_heat: bool,
    extraction_sink_temperature_c: Option<f64>,
    initial_parcel_kg_m2: f64,
}

impl ThermalCoupling {
    fn read(input: &Value) -> Result<Self, String> {
        fields(
            input,
            "thermal coupling",
            &[
                "reaction_heat",
                "extraction_sink_temperature_c",
                "initial_parcel_kg_m2",
                "source",
            ],
        )?;
        label(input, "source")?;
        let reaction_heat = match input.get("reaction_heat") {
            Some(Value::Bool(value)) => *value,
            None => false,
            _ => return Err("reaction_heat must be a boolean.".into()),
        };
        let extraction_sink_temperature_c = input
            .get("extraction_sink_temperature_c")
            .map(|_| bounded(input, "extraction_sink_temperature_c", 0.0, 1600.0))
            .transpose()?;
        Ok(Self {
            reaction_heat,
            extraction_sink_temperature_c,
            initial_parcel_kg_m2: bounded(input, "initial_parcel_kg_m2", 0.0, 1e9)?,
        })
    }

    fn needs_populations(&self) -> bool {
        self.initial_parcel_kg_m2 > 0.0
            && (self.reaction_heat || self.extraction_sink_temperature_c.is_some())
    }
}

fn isolation_fraction(input: &Value) -> Result<f64, String> {
    fields(
        input,
        "garnet fractionation",
        &["phases", "isolation_fraction", "mode"],
    )?;
    let phases = list(field(input, "phases")?, "fractionating phases", 1, 1)?;
    if phases[0].text() != Some("g") || label(input, "mode")? != "prograde-growth-only" {
        return Err("Use garnet (\"g\") with prograde-growth-only fractionation.".into());
    }
    bounded(input, "isolation_fraction", 0.0, 1.0)
}

#[derive(Clone, Copy, Default)]
pub(super) struct Removal {
    pub(super) fluid: f64,
    pub(super) melt: f64,
    pub(super) garnet: f64,
}

impl Removal {
    pub(super) fn fraction(self, phase: &str) -> f64 {
        match phase {
            "H2O" => self.fluid,
            "liq" => self.melt,
            "g" => self.garnet,
            _ => 0.0,
        }
    }
}

struct PhaseInventory {
    calibration_phase: usize,
    composition: Proportions,
    formula_mol_per_initial_kg: f64,
}

impl PhaseInventory {
    fn enthalpy_kj_per_initial_kg(&self, states: &[State<'_>]) -> Result<f64, String> {
        let state = &states[self.calibration_phase];
        let enthalpy = state
            .molar_enthalpy_kj(&self.composition)
            .ok_or_else(|| format!("Invalid enthalpy of calibrated phase {}.", state.phase.code))?;
        Ok(enthalpy * self.formula_mol_per_initial_kg)
    }
}

#[derive(Default)]
pub(super) struct HeatSources {
    pub(super) reaction_j_m2: f64,
    pub(super) fluid_j_m2: f64,
    pub(super) melt_j_m2: f64,
}

impl HeatSources {
    pub(super) fn total(&self) -> f64 {
        self.reaction_j_m2 + self.fluid_j_m2 + self.melt_j_m2
    }
}

pub(super) struct EquilibriumFrame<'a> {
    pub(super) condition: Point,
    pub(super) solution: &'a Solution,
    pub(super) matrix_kg_before: f64,
    pub(super) removal: Removal,
}

pub(super) struct Feedback {
    heat: Option<ThermalCoupling>,
    isolation_fraction: f64,
    previous_temperature_c: Option<f64>,
    previous_matrix_garnet_kg: f64,
    previous_assemblage: Vec<PhaseInventory>,
}

impl Feedback {
    pub(super) fn read(request: &Value, math: ScalarMath) -> Result<Option<Self>, String> {
        let heat = request.get("thermal_coupling");
        let isolation = request.get("fractionation");
        if request.get("coupled_model").is_none() && heat.is_none() && isolation.is_none() {
            return Ok(None);
        }
        if request.get("coupled_model").and_then(Value::text) != Some(MODEL)
            || math != ScalarMath::Portable
        {
            return Err(format!(
                "Use coupled_model {MODEL} and portable metapelite equilibrium for thermal coupling or garnet fractionation."
            ));
        }
        Ok(Some(Self {
            heat: heat.map(ThermalCoupling::read).transpose()?,
            isolation_fraction: isolation
                .map(isolation_fraction)
                .transpose()?
                .unwrap_or(0.0),
            previous_temperature_c: None,
            previous_matrix_garnet_kg: 0.0,
            previous_assemblage: Vec::new(),
        }))
    }

    pub(super) fn needs_populations(&self) -> bool {
        self.heat
            .as_ref()
            .is_some_and(ThermalCoupling::needs_populations)
    }

    pub(super) fn isolate_garnet(
        &mut self,
        inventory: &mut Inventory,
        frame: &mut EquilibriumFrame<'_>,
    ) -> Result<Composition, String> {
        let temperature = frame.condition.temperature_c;
        let warming = self
            .previous_temperature_c
            .is_some_and(|last| temperature > last);
        self.previous_temperature_c = Some(temperature);
        let Some(garnet) = frame.solution.phases.iter().find(|phase| phase.code == "g") else {
            self.previous_matrix_garnet_kg = 0.0;
            return Ok(Composition::default());
        };
        let garnet_kg = frame.matrix_kg_before * garnet.fraction;
        let growth = (garnet_kg - self.previous_matrix_garnet_kg).max(0.0);
        let isolated = if warming {
            self.isolation_fraction * growth
        } else {
            0.0
        };
        self.previous_matrix_garnet_kg = garnet_kg - isolated;
        frame.removal.garnet = isolated / garnet_kg;
        let components = garnet
            .component_mass
            .map(|amount| amount * frame.matrix_kg_before * frame.removal.garnet);
        for (oxide, &isolated) in components.iter().enumerate() {
            inventory.retained[oxide] -= isolated;
            inventory.cores[oxide] += isolated;
            if !inventory.retained[oxide].is_finite()
                || (oxide != OXYGEN && inventory.retained[oxide] < -1e-13)
            {
                return Err("Garnet isolation exceeded the retained oxide inventory.".into());
            }
            if oxide != OXYGEN && inventory.retained[oxide] < 0.0 {
                inventory.retained[oxide] = 0.0;
            }
        }
        Ok(components)
    }

    pub(super) fn energy_sources(
        &mut self,
        calibration: &Calibration,
        frame: &EquilibriumFrame<'_>,
    ) -> Result<HeatSources, String> {
        let Some(heat) = self.heat.as_ref().filter(|heat| heat.needs_populations()) else {
            return Ok(HeatSources::default());
        };
        let Point {
            pressure_gpa,
            temperature_c,
        } = frame.condition;
        let math = ScalarMath::Portable;
        let states = calibration.enthalpy_states(pressure_gpa, temperature_c, math)?;
        let sink = heat
            .extraction_sink_temperature_c
            .map(|temperature| calibration.enthalpy_states(pressure_gpa, temperature, math))
            .transpose()?;
        let mut sources = HeatSources::default();
        let mut current_enthalpy = 0.0;
        let mut current_retained = Vec::with_capacity(frame.solution.active_populations.len());
        for active in &frame.solution.active_populations {
            let mut population = PhaseInventory {
                calibration_phase: active.calibration_phase,
                composition: active.composition,
                formula_mol_per_initial_kg: frame.matrix_kg_before * active.formula_mol_per_kg_bulk,
            };
            let enthalpy = population.enthalpy_kj_per_initial_kg(&states)?;
            current_enthalpy += enthalpy;
            let phase = states[active.calibration_phase].phase.code.as_str();
            let removed = frame.removal.fraction(phase);
            if let Some(sink) = &sink
                && removed > 0.0
                && matches!(phase, "H2O" | "liq")
            {
                let sink_enthalpy = population.enthalpy_kj_per_initial_kg(sink)?;
                let energy_lost =
                    (enthalpy - sink_enthalpy) * removed * heat.initial_parcel_kg_m2 * 1000.0;
                if phase == "H2O" {
                    sources.fluid_j_m2 -= energy_lost;
                } else {
                    sources.melt_j_m2 -= energy_lost;
                }
            }
            population.formula_mol_per_initial_kg *= 1.0 - removed;
            if population.formula_mol_per_initial_kg > 0.0 {
                current_retained.push(population);
            }
        }
        if heat.reaction_heat && !self.previous_assemblage.is_empty() {
            // Evaluate both assemblages at the new P–T, so sensible heating and
            // pressure changes of unchanged phases are already in the column path.
            let previous_enthalpy =
                self.previous_assemblage
                    .iter()
                    .try_fold(0.0, |sum, population| {
                        Ok::<_, String>(sum + population.enthalpy_kj_per_initial_kg(&states)?)
                    })?;
            sources.reaction_j_m2 =
                -(current_enthalpy - previous_enthalpy) * heat.initial_parcel_kg_m2 * 1000.0;
        }
        self.previous_assemblage = current_retained;
        if sources.total().is_finite() {
            Ok(sources)
        } else {
            Err("The parcel's heat exchange exceeds the numerical range.".into())
        }
    }
}
