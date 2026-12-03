//! Dispatch for explicit-input, read-only scientific calculations.

mod calibration;
mod diagnose;

use crate::{
    aqueous::{speciation, transport},
    compositional, cross_section,
    crystal::xrd,
    diffusion, emulator,
    experiment::{field, label, number},
    geomorphology, ingest, isotopes,
    json::Value,
    magma,
    packs::{Pack, sha256_hex},
    planetary::crater_age,
    project::study::claims,
    spatial_stats, spectroscopy,
    stratigraphy::{age_depth, backstrip},
    structural, tectonics, thermobarometry, uq,
};

pub(crate) struct Workflow {
    pub command: &'static str,
    pub action: &'static str,
    pub tool: &'static str,
    pub format: &'static str,
    pub description: &'static str,
    pub required: &'static [(&'static str, &'static str)],
    pub optional: &'static [(&'static str, &'static str)],
    calculate: Calculation,
}

type Local = fn(&Value) -> Result<Value, String>;
type PackBound = fn(&Value, &[&Pack]) -> Result<Value, String>;

enum Calculation {
    Local(Local),
    PackBound(PackBound, fn(&Value) -> bool),
}

impl Workflow {
    pub(crate) fn needs_packs(&self, request: &Value) -> bool {
        match self.calculate {
            Calculation::Local(_) => false,
            Calculation::PackBound(_, predicate) => predicate(request),
        }
    }

    pub(crate) fn run(&self, request: &Value, installed: &[&Pack]) -> Result<Value, String> {
        match self.calculate {
            Calculation::Local(run) => run(request),
            Calculation::PackBound(run, _) => run(request, installed),
        }
    }
}

pub(crate) static WORKFLOWS: &[Workflow] = &[
    Workflow {
        command: "research",
        action: "diagnose",
        tool: "diagnose_reference_residuals",
        format: diagnose::FORMAT,
        description: "Recalculate a capsule or field control and quantify supported observation and sensitivity residuals.",
        required: &[("case", "string")],
        optional: &[
            ("project", "object"),
            ("capsule_contrasts", "boolean"),
            ("attribution", "boolean"),
        ],
        calculate: Calculation::PackBound(diagnose::run, diagnose::needs_packs),
    },
    Workflow {
        command: "research",
        action: "calibrate",
        tool: "run_calibration_attribution",
        format: calibration::FORMAT,
        description: "Quantify water, redox-buffer (FMQ/NNO/HM), domain-bulk, and minor-oxide residual attributions for benchmark controls.",
        required: &[("case", "string")],
        optional: &[
            ("oxides_wt_percent", "object"),
            ("pressure_gpa", "number"),
            ("temperature_c", "number"),
            ("buffer", "string"),
            ("delta_log_f_o2", "number"),
        ],
        calculate: Calculation::PackBound(calibration::run, calibration::needs_packs),
    },
    Workflow {
        command: "study",
        action: "claim-audit",
        tool: "audit_scientific_claim",
        format: claims::FORMAT,
        description: "Replay a comparison and audit a quantitative claim against every reserved observation.",
        required: &[
            ("statement", "string"),
            ("null_hypothesis", "string"),
            ("alternative_hypothesis", "string"),
            ("comparison", "object"),
            ("criteria", "object"),
            ("evidence_streams", "array"),
        ],
        optional: &[
            ("sobol_receipt", "object"),
            ("parameter_robustness", "object"),
            ("bayes_factor", "object"),
        ],
        calculate: Calculation::PackBound(claims::run, |_| true),
    },
    Workflow {
        command: "spatial",
        action: "krige",
        tool: "run_barrier_kriging",
        format: spatial_stats::FORMAT,
        description: "Run ordinary kriging within fault-bounded regions or around mapped traces and report leave-one-out diagnostics.",
        required: &[
            ("source", "string"),
            ("unit", "string"),
            ("observations", "array"),
            ("queries", "array"),
        ],
        optional: &[
            ("origin", "object"),
            ("barriers", "array"),
            ("terrane_layer", "object"),
            ("fault_layers", "array"),
            ("routing_grid", "object"),
            ("anisotropy", "object"),
            ("variogram", "object"),
            ("variogram_direction_deg", "number"),
        ],
        calculate: Calculation::PackBound(spatial_stats::run, spatial_stats::needs_packs),
    },
    Workflow {
        command: "section",
        action: "assemble",
        tool: "assemble_geological_section",
        format: cross_section::ASSEMBLY,
        description: "Replay a geological section and its jointly registered thermal or gravity receipts for publication.",
        required: &[("section", "object")],
        optional: &[("gravity", "object"), ("thermal", "object")],
        calculate: Calculation::PackBound(cross_section::assemble, |_| true),
    },
    Workflow {
        command: "section",
        action: "build",
        tool: "build_geological_section",
        format: cross_section::SECTION,
        description: "Assemble a pinned terrain profile, survey unit brackets, boreholes and explicit structural projections.",
        required: &[
            ("body", "string"),
            ("start", "object"),
            ("end", "object"),
            ("samples", "integer"),
            ("terrain", "object"),
        ],
        optional: &[
            ("survey_layers", "array"),
            ("fault_layers", "array"),
            ("borehole_layers", "array"),
            ("borehole_swath_m", "number"),
            ("structure_projections", "array"),
            ("interpreted_units", "array"),
        ],
        calculate: Calculation::PackBound(cross_section::build, |_| true),
    },
    Workflow {
        command: "section",
        action: "gravity",
        tool: "run_section_gravity",
        format: cross_section::GRAVITY,
        description: "Compute vertical gravity from density contrasts in two-dimensional polygons.",
        required: &[("source", "string"), ("stations", "array")],
        optional: &[
            ("density_polygons", "array"),
            ("section", "object"),
            ("section_density_contrasts", "array"),
        ],
        calculate: Calculation::PackBound(cross_section::gravity, |request| {
            request.get("section").is_some()
        }),
    },
    Workflow {
        command: "section",
        action: "thermal",
        tool: "run_section_thermal",
        format: cross_section::THERMAL,
        description: "Solve a steady two-dimensional conductive section with harmonic thermal properties.",
        required: &[
            ("source", "string"),
            ("width", "integer"),
            ("height", "integer"),
            ("dx_m", "number"),
            ("dz_m", "number"),
            ("conductivity_w_m_k", "number-or-array"),
            ("heat_production_w_m3", "number-or-array"),
            ("surface_c", "number-or-array"),
            ("base_c", "number-or-array"),
        ],
        optional: &[
            ("left_c", "number-or-array"),
            ("right_c", "number-or-array"),
            ("isotherms_c", "array"),
            ("heat_flow_calibration", "object"),
            ("section_materials", "object"),
            ("isograds", "array"),
        ],
        calculate: Calculation::PackBound(cross_section::thermal, |request| {
            request.get("heat_flow_calibration").is_some()
                || request.get("section_materials").is_some()
        }),
    },
    Workflow {
        command: "section",
        action: "restore",
        tool: "restore_cross_section",
        format: cross_section::RESTORE,
        description: "Check 2D cross-section bed-length conservation, Epard–Groshong excess-area detachment depth, loose-line spread, and geometric impossibility flags.",
        required: &[("source", "string"), ("horizons", "array")],
        optional: &[
            ("section", "object"),
            ("pin_line_x_m", "number"),
            ("loose_line_x_m", "number"),
            ("bed_length_tolerance_fraction", "number"),
            ("shortening_agreement_tolerance_fraction", "number"),
            ("faults", "array"),
        ],
        calculate: Calculation::PackBound(cross_section::restore, |request| {
            request.get("section").is_some()
        }),
    },
    Workflow {
        command: "structural",
        action: "fabric",
        tool: "analyze_structural_fabric",
        format: structural::FABRIC_FORMAT,
        description: "Compute Schmidt/Wulff lower or upper hemisphere stereonets, Bingham eigenvalues, cylindrical fold pi/beta axes, Vollmer P/G/R, Fisher mean, and Kamb contours.",
        required: &[("source", "string")],
        optional: &[
            ("projection", "string"),
            ("hemisphere", "string"),
            ("planes", "array"),
            ("lines", "array"),
            ("small_circles", "array"),
        ],
        calculate: Calculation::Local(structural::analyze_fabric),
    },
    Workflow {
        command: "structural",
        action: "paleostress",
        tool: "invert_paleostress",
        format: structural::PALEOSTRESS_FORMAT,
        description: "Invert Angelier/Bott reduced stress tensors from fault-slip slickenlines (single or multi-phase) and evaluate 3D fault slip and dilation tendencies.",
        required: &[("source", "string"), ("fault_slips", "array")],
        optional: &[
            ("max_phases", "integer"),
            ("misfit_threshold_deg", "number"),
            ("stress_evaluation", "object"),
        ],
        calculate: Calculation::PackBound(structural::invert_paleostress, structural::needs_packs),
    },
    Workflow {
        command: "compositional",
        action: "analyze",
        tool: "analyze_compositional_data",
        format: compositional::FORMAT,
        description: "Evaluate Aitchison transforms, balances, simplex algebra, PCA, regression or discrimination.",
        required: &[("operation", "string")],
        optional: &[
            ("parts", "array"),
            ("other", "array"),
            ("power", "number"),
            ("partition", "array"),
            ("reference_part", "integer"),
            ("samples", "array"),
            ("predictors", "array"),
            ("labels", "array"),
            ("queries", "array"),
        ],
        calculate: Calculation::Local(compositional::run),
    },
    Workflow {
        command: "ingest",
        action: "coordinates",
        tool: "convert_coordinates",
        format: ingest::coords::FORMAT,
        description: "Convert DMS, DDM, UTM, OSGB36/OSTN15, NTv2, EPSG or custom CRS coordinates with explicit datum metadata.",
        required: &[("system", "string")],
        optional: &[
            ("latitude", "number-or-string"),
            ("longitude", "number-or-string"),
            ("decimal", "string"),
            ("easting_m", "number"),
            ("northing_m", "number"),
            ("zone", "integer"),
            ("hemisphere", "string"),
            ("datum", "string"),
            ("epsg", "integer"),
            ("from_epsg", "integer"),
            ("to_epsg", "integer"),
            ("from_crs", "object"),
            ("to_crs", "object"),
            ("direction", "string"),
            ("latitude_deg", "number"),
            ("longitude_deg", "number"),
            ("datum_shift", "object"),
            ("ntv2", "object"),
            ("ostn15", "object"),
        ],
        calculate: Calculation::Local(ingest::coords::convert),
    },
    Workflow {
        command: "spectra",
        action: "mgm",
        tool: "fit_modified_gaussian_spectrum",
        format: spectroscopy::mgm::FORMAT,
        description: "Fit bounded absorption bands in log reflectance and report residuals.",
        required: &[
            ("source", "string"),
            ("spectrum", "array"),
            ("bands", "array"),
        ],
        optional: &[],
        calculate: Calculation::Local(spectroscopy::mgm::run),
    },
    Workflow {
        command: "magma",
        action: "degas",
        tool: "run_magma_decompression",
        format: magma::DEGASSING,
        description: "Solve open or closed H₂O–CO₂ degassing with explicit calibrated partial-pressure solubility laws.",
        required: &[
            ("source", "string"),
            ("calibration", "object"),
            ("temperature_c", "number"),
            ("mode", "string"),
            ("pressures_mpa", "array"),
            ("water_kg_per_kg_dry_melt", "number"),
            ("co2_kg_per_kg_dry_melt", "number"),
        ],
        optional: &[],
        calculate: Calculation::Local(magma::degas),
    },
    Workflow {
        command: "magma",
        action: "emulate",
        tool: "run_gibbs_emulator",
        format: emulator::FORMAT,
        description: "Evaluate hash-pinned Gibbs emulator weights with nonnegative oxide mass closure and automatic exact fallback.",
        required: &[
            ("exact", "object"),
            ("maximum_phase_fraction_error", "number"),
        ],
        optional: &[("weights_json", "string"), ("weights_sha256", "string")],
        calculate: Calculation::Local(emulator::run),
    },
    Workflow {
        command: "tectonics",
        action: "seismicity",
        tool: "run_seismic_catalog_statistics",
        format: tectonics::CATALOG,
        description: "Estimate magnitude completeness, b-value, depth percentiles and optional Omori–Utsu decay.",
        required: &[
            ("source", "string"),
            ("magnitude_type", "string"),
            ("bin_width", "number"),
        ],
        optional: &[
            ("events", "array"),
            ("catalog", "string"),
            ("aftershock_window", "object"),
        ],
        calculate: Calculation::Local(tectonics::seismicity),
    },
    Workflow {
        command: "tectonics",
        action: "strength",
        tool: "run_lithospheric_yield_strength",
        format: tectonics::strength::FORMAT,
        description: "Calculate a layered Byerlee and power-law creep envelope with optional hypocenter-depth comparison.",
        required: &[
            ("source", "string"),
            ("regime", "string"),
            ("surface_temperature_c", "number"),
            ("surface_heat_flow_mw_m2", "number"),
            ("heat_flow_source", "string"),
            ("strain_rate_s_inverse", "number"),
            ("fluid_density_kg_m3", "number"),
            ("excess_pore_pressure_fraction", "number"),
            ("samples_per_layer", "integer"),
            ("layers", "array"),
        ],
        optional: &[("seismicity", "object")],
        calculate: Calculation::Local(tectonics::strength::run),
    },
    Workflow {
        command: "tectonics",
        action: "dislocation",
        tool: "run_okada_dislocation",
        format: tectonics::dislocation::FORMAT,
        description: "Calculate Okada half-space displacement, strain and stress changes from a finite rectangular slip patch.",
        required: &[
            ("source", "string"),
            ("fault", "object"),
            ("poisson_ratio", "number"),
            ("shear_modulus_gpa", "number"),
            ("stations", "array"),
        ],
        optional: &[],
        calculate: Calculation::Local(tectonics::dislocation::run),
    },
    Workflow {
        command: "tectonics",
        action: "fault-stress",
        tool: "run_fault_stress",
        format: tectonics::FAULT,
        description: "Resolve effective normal and shear stress and slip and dilation tendency on explicit or source-pinned fault planes.",
        required: &[
            ("source", "string"),
            ("tensor_enu_mpa", "object"),
            ("pore_pressure_mpa", "number"),
            ("faults", "array"),
        ],
        optional: &[],
        calculate: Calculation::PackBound(tectonics::stress, tectonics::uses_mapped_fault),
    },
    Workflow {
        command: "geomorph",
        action: "drainage",
        tool: "run_terrain_drainage",
        format: geomorphology::TERRAIN,
        description: "Calculate terrain derivatives, priority-flood D8 drainage, contributing area and channel chi.",
        required: &[
            ("source", "string"),
            ("channel_area_m2", "number"),
            ("reference_area_m2", "number"),
            ("concavity", "number"),
        ],
        optional: &[
            ("grid", "object"),
            ("width", "integer"),
            ("height", "integer"),
            ("dx_m", "number"),
            ("dy_m", "number"),
            ("elevation_m", "array"),
        ],
        calculate: Calculation::PackBound(
            geomorphology::terrain_from_request,
            geomorphology::needs_grid_pack,
        ),
    },
    Workflow {
        command: "geomorph",
        action: "flexure",
        tool: "run_flexural_profile",
        format: geomorphology::FLEXURE,
        description: "Evaluate uniaxial elastic deflection from a periodic load profile.",
        required: &[
            ("source", "string"),
            ("spacing_m", "number"),
            ("load_pa", "array"),
            ("elastic_thickness_m", "number"),
            ("young_modulus_pa", "number"),
            ("poisson_ratio", "number"),
            ("density_contrast_kg_m3", "number"),
        ],
        optional: &[],
        calculate: Calculation::Local(geomorphology::flexure),
    },
    Workflow {
        command: "spectra",
        action: "unmix",
        tool: "run_spectral_unmixing",
        format: spectroscopy::FORMAT,
        description: "Solve nonnegative least squares for aligned measured and library spectra.",
        required: &[
            ("source", "string"),
            ("ordinate_unit", "string"),
            ("wavelength_nm", "array"),
            ("measured", "array"),
            ("endmembers", "array"),
        ],
        optional: &[],
        calculate: Calculation::Local(spectroscopy::unmix),
    },
    Workflow {
        command: "crystal",
        action: "xrd",
        tool: "run_powder_xrd",
        format: xrd::FORMAT,
        description: "Generate indexed powder reflections from a CIF with explicit symmetry and supplied or bundled scattering factors.",
        required: &[
            ("source", "string"),
            ("wavelength_angstrom", "number"),
            ("maximum_index", "integer"),
            ("two_theta_min_deg", "number"),
            ("two_theta_max_deg", "number"),
        ],
        optional: &[
            ("cif", "string"),
            ("use_bundled_calcite", "boolean"),
            ("form_factors", "array"),
        ],
        calculate: Calculation::Local(xrd::run),
    },
    Workflow {
        command: "planetary",
        action: "csfd",
        tool: "run_crater_chronology",
        format: crater_age::FORMAT,
        description: "Fit a crater count age and Poisson bounds with the lunar Neukum chronology or an explicitly sourced calibration.",
        required: &[
            ("source", "string"),
            ("area_km2", "number"),
            ("chronology", "object"),
            ("bins", "array"),
        ],
        optional: &[],
        calculate: Calculation::Local(crater_age::run),
    },
    Workflow {
        command: "stratigraphy",
        action: "backstrip",
        tool: "run_basin_backstripping",
        format: backstrip::FORMAT,
        description: "Decompact an interpreted borehole column and compute Airy or flexural tectonic subsidence and optional basal thermal maturity.",
        required: &[
            ("source", "string"),
            ("layers", "array"),
            ("water_density_kg_m3", "number"),
            ("mantle_density_kg_m3", "number"),
        ],
        optional: &[
            ("conductive_geotherm", "object"),
            ("transient_thermal", "object"),
            ("flexure_profile", "object"),
        ],
        calculate: Calculation::PackBound(backstrip::run, backstrip::needs_packs),
    },
    Workflow {
        command: "stratigraphy",
        action: "maturity",
        tool: "run_easy_ro_history",
        format: backstrip::MATURITY,
        description: "Integrate Easy%Ro vitrinite maturation along a thermal history.",
        required: &[("source", "string"), ("history", "array")],
        optional: &[],
        calculate: Calculation::Local(backstrip::maturity),
    },
    Workflow {
        command: "stratigraphy",
        action: "age-depth",
        tool: "run_age_depth_model",
        format: age_depth::FORMAT,
        description: "Infer a monotonic age–depth envelope with gamma accumulation innovations, a recorded sampler seed and known hiatus offsets.",
        required: &[
            ("source", "string"),
            ("depth_knots_m", "array"),
            ("horizons", "array"),
            ("top_age_min_ma", "number"),
            ("top_age_max_ma", "number"),
            ("mean_myr_per_m", "number"),
            ("gamma_shape", "number"),
            ("memory", "number"),
            ("walkers", "integer"),
            ("steps", "integer"),
            ("burn_in", "integer"),
            ("seed", "integer"),
        ],
        optional: &[("hiatuses", "array")],
        calculate: Calculation::Local(age_depth::run),
    },
    Workflow {
        command: "aqueous",
        action: "speciate",
        tool: "run_aqueous_speciation",
        format: speciation::FORMAT,
        description: "Solve aqueous component balances, activity corrections and charge balance for the prescribed carbon boundary.",
        required: &[
            ("source", "string"),
            ("totals_mol_kgw", "object"),
            ("temperature_c", "number"),
            ("activity_model", "string"),
            ("boundary", "object"),
        ],
        optional: &[("eh_v", "number"), ("balance_on", "string")],
        calculate: Calculation::Local(speciation::run),
    },
    Workflow {
        command: "aqueous",
        action: "eh-ph",
        tool: "run_eh_ph_diagram",
        format: speciation::EH_PH,
        description: "Evaluate dissolved iron valence predominance, saturation indices and unsupported cells on an imposed Eh and pH grid.",
        required: &[
            ("solution", "object"),
            ("ph_min", "number"),
            ("ph_max", "number"),
            ("eh_min_v", "number"),
            ("eh_max_v", "number"),
            ("ph_cells", "integer"),
            ("eh_cells", "integer"),
        ],
        optional: &[],
        calculate: Calculation::Local(speciation::diagram),
    },
    Workflow {
        command: "aqueous",
        action: "transport",
        tool: "run_reactive_transport_1d",
        format: transport::FORMAT,
        description: "Run conservative 1D advection–dispersion with optional effective calcite kinetics and porosity change.",
        required: &[
            ("source", "string"),
            ("length_m", "number"),
            ("cells", "integer"),
            ("porosity", "number"),
            ("darcy_flux_m_s", "number"),
            ("dispersion_m2_s", "number"),
            ("duration_s", "number"),
            ("outputs", "integer"),
            ("components", "array"),
        ],
        optional: &[
            ("calcite", "object"),
            ("inlet_boundary", "string"),
            ("maximum_time_step_s", "number"),
            ("advection_reconstruction", "string"),
            ("inlet_ramp_s", "number"),
        ],
        calculate: Calculation::Local(transport::run),
    },
    Workflow {
        command: "thermobarometry",
        action: "",
        tool: "run_epma_thermobarometry",
        format: thermobarometry::FORMAT,
        description: "Normalize measured EPMA oxides and evaluate paired mineral-liquid thermometry, barometry and hygrometry.",
        required: &[("source", "string"), ("analyses", "array")],
        optional: &[
            ("olivine_liquid", "object"),
            ("clinopyroxene", "object"),
            ("plagioclase_liquid", "object"),
            ("plagioclase_hygrometry", "object"),
            ("garnet_biotite", "object"),
            ("gasp", "object"),
        ],
        calculate: Calculation::Local(thermobarometry::run),
    },
    Workflow {
        command: "magma",
        action: "afc",
        tool: "run_magma_afc",
        format: magma::AFC,
        description: "Evaluate combined wallrock assimilation and fractional crystallization with elemental and isotope inventory closure.",
        required: &[
            ("source", "string"),
            ("assimilation_to_crystallization_ratio", "number"),
            ("crystallized_mass_per_initial_magma", "number"),
            ("components", "array"),
        ],
        optional: &[],
        calculate: Calculation::Local(magma::afc),
    },
    Workflow {
        command: "magma",
        action: "viscosity",
        tool: "run_melt_viscosity",
        format: magma::VISCOSITY,
        description: "Calculate the Giordano–Russell–Dingwell VFT viscosity of a silicate liquid.",
        required: &[
            ("source", "string"),
            ("dry_oxides_wt_percent", "object"),
            ("water_wt_percent", "number"),
            ("temperature_k", "number"),
        ],
        optional: &[("fluorine_wt_percent", "number")],
        calculate: Calculation::Local(magma::viscosity),
    },
    Workflow {
        command: "diffusion",
        action: "closure",
        tool: "run_dodson_closure",
        format: diffusion::CLOSURE,
        description: "Calculate a Dodson closure temperature for a sphere or cylinder and report radius and cooling-rate sensitivity.",
        required: &[
            ("kinetics", "object"),
            ("radius_um", "number"),
            ("cooling_rate_k_myr", "number"),
        ],
        optional: &[("geometry", "string")],
        calculate: Calculation::Local(diffusion::closure),
    },
    Workflow {
        command: "diffusion",
        action: "garnet",
        tool: "run_garnet_diffusion_geospeedometry",
        format: diffusion::garnet::FORMAT,
        description: "Model closed Fe–Mg redistribution in Mn-poor garnet or fit its isothermal residence duration.",
        required: &[
            ("source", "string"),
            ("radius_um", "number"),
            ("temperature_c", "number"),
            ("pressure_gpa", "number"),
            ("integration_steps", "integer"),
            ("profile", "array"),
        ],
        optional: &[
            ("geometry", "string"),
            ("duration_myr", "number"),
            ("maximum_duration_myr", "number"),
        ],
        calculate: Calculation::Local(diffusion::garnet::run),
    },
    Workflow {
        command: "diffusion",
        action: "trajectory",
        tool: "run_radial_diffusion",
        format: diffusion::DIFFUSION,
        description: "Integrate radial diffusion using a prescribed temperature history and a source-pinned diffusivity.",
        required: &[
            ("kinetics", "object"),
            ("radius_um", "number"),
            ("radial_cells", "integer"),
            ("steps_per_interval", "integer"),
            ("history", "array"),
            ("mode", "string"),
        ],
        optional: &[
            ("geometry", "string"),
            ("initial_fraction", "number"),
            ("alpha_stopping_um", "number"),
        ],
        calculate: Calculation::Local(diffusion::trajectory),
    },
    Workflow {
        command: "uq",
        action: "sobol",
        tool: "run_sobol_sensitivity",
        format: uq::SOBOL,
        description: "Estimate first- and total-order Sobol sensitivity indices from an explicit offline forward model.",
        required: &[
            ("source", "string"),
            ("model", "object"),
            ("parameters", "array"),
            ("seed", "integer"),
            ("base_samples", "integer"),
            ("bootstrap_replicates", "integer"),
        ],
        optional: &[],
        calculate: Calculation::PackBound(uq::sensitivity, uq::needs_packs),
    },
    Workflow {
        command: "uq",
        action: "invert",
        tool: "run_bayesian_inversion",
        format: uq::INVERSION,
        description: "Invert an offline calcite, thermal or coupled-transect trajectory with bounded priors, seed and held-out observations.",
        required: &[
            ("source", "string"),
            ("model", "object"),
            ("parameters", "array"),
            ("observations", "array"),
            ("seed", "integer"),
            ("walkers", "integer"),
            ("steps", "integer"),
            ("burn_in", "integer"),
        ],
        optional: &[("posterior_draw_limit", "integer")],
        calculate: Calculation::PackBound(uq::invert, uq::needs_packs),
    },
    Workflow {
        command: "uq",
        action: "derivatives",
        tool: "run_forward_derivatives",
        format: uq::DERIVATIVE,
        description: "Calculate tangent sensitivities for a thermal or calcite trajectory or analytical derivatives of a calibrated metapelite phase.",
        required: &[("source", "string"), ("model", "object")],
        optional: &[("parameter", "string"), ("value", "number")],
        calculate: Calculation::Local(uq::derivatives),
    },
    Workflow {
        command: "uq",
        action: "nested",
        tool: "run_nested_sampling",
        format: uq::nested::NESTED_FORMAT,
        description: "Estimate Bayesian marginal log-evidence (log Z), information H, and pairwise Bayes factors via ellipsoidal nested sampling.",
        required: &[("source", "string"), ("seed", "integer")],
        optional: &[
            ("live_points", "integer"),
            ("evidence_tolerance", "number"),
            ("max_iterations", "integer"),
            ("model", "object"),
            ("parameters", "array"),
            ("observations", "array"),
            ("models", "array"),
        ],
        calculate: Calculation::PackBound(uq::nested::nested, uq::nested::needs_packs),
    },
    Workflow {
        command: "uq",
        action: "joint",
        tool: "run_joint_inversion",
        format: uq::joint::JOINT_FORMAT,
        description: "Invert shared burial depth, heat flux, exhumation rate, radiogenic heat production, and retained water across coupled petrology, thermochronology, and thermal-gravity observables.",
        required: &[
            ("source", "string"),
            ("seed", "integer"),
            ("parameters", "array"),
            ("observations", "array"),
        ],
        optional: &[
            ("walkers", "integer"),
            ("steps", "integer"),
            ("burn_in", "integer"),
            ("live_points", "integer"),
            ("evidence_tolerance", "number"),
            ("defaults", "object"),
            ("crust", "object"),
            ("metapelite_bulk", "object"),
        ],
        calculate: Calculation::PackBound(uq::joint::joint, uq::joint::needs_packs),
    },
    Workflow {
        command: "isotopes",
        action: "stable",
        tool: "analyze_stable_isotopes",
        format: isotopes::STABLE_FORMAT,
        description: "Convert VSMOW/VPDB stable isotope scales, compute equilibrium mineral-mineral/water fractionation factors and temperatures, Rayleigh vs. closed distillation, Taylor water-rock exchange, and Delta47 clumped thermometry.",
        required: &[("source", "string")],
        optional: &[
            ("conversions", "array"),
            ("fractionation_pairs", "array"),
            ("thermometry", "array"),
            ("rayleigh", "object"),
            ("water_rock", "object"),
            ("clumped", "array"),
        ],
        calculate: Calculation::Local(isotopes::analyze_stable),
    },
    Workflow {
        command: "isotopes",
        action: "radiogenic",
        tool: "run_radiogenic_isotopes",
        format: isotopes::RADIOGENIC_FORMAT,
        description: "Compute decay-corrected initial Sr-Nd-Pb ratios, epsilon Nd(t), CHUR and DM model ages, Stacey-Kramers two-stage Pb evolution, binary hyperbolic mixing, and DePaolo isotopic AFC trajectories.",
        required: &[("source", "string")],
        optional: &[
            ("rb_decay_model", "string"),
            ("chur_model", "string"),
            ("crust_sm_nd", "number"),
            ("samples", "array"),
            ("pb_samples", "array"),
            ("pb_curve_ages_ma", "array"),
            ("mixing", "object"),
            ("afc", "object"),
        ],
        calculate: Calculation::Local(isotopes::analyze_radiogenic),
    },
    Workflow {
        command: "isotopes",
        action: "isochron",
        tool: "run_york_isochron",
        format: isotopes::ISOCHRON_FORMAT,
        description: "Perform exact York (2004) correlated-error isochron regression (slope, intercept, Model-1/3 uncertainties, MSWD, p-value, and Rb-Sr/Sm-Nd/Lu-Hf/Pb-Pb ages).",
        required: &[("source", "string"), ("points", "array")],
        optional: &[
            ("system", "string"),
            ("uncertainty_level", "string"),
            ("rb_decay_model", "string"),
            ("x_label", "string"),
            ("y_label", "string"),
        ],
        calculate: Calculation::Local(isotopes::run_york_isochron),
    },
    Workflow {
        command: "isotopes",
        action: "cosmogenic",
        tool: "run_cosmogenic_exposure",
        format: isotopes::COSMOGENIC_FORMAT,
        description: "Compute Lal (1991) / Stone (2000) production scaling, spallation/muon depth attenuation, 10Be/26Al exposure ages, steady erosion rates, and two-nuclide exposure-burial banana diagrams.",
        required: &[("source", "string"), ("samples", "array")],
        optional: &[
            ("production_model", "string"),
            ("include_muons", "boolean"),
            ("elevation_pack", "string"),
            ("elevation_layer", "string"),
        ],
        calculate: Calculation::PackBound(
            isotopes::analyze_cosmogenic,
            isotopes::cosmogenic_needs_packs,
        ),
    },
];

pub(crate) fn bounded(input: &Value, key: &str, low: f64, high: f64) -> Result<f64, String> {
    let value = number(input, key)?;
    (low..=high)
        .contains(&value)
        .then_some(value)
        .ok_or_else(|| format!("Use {key} between {low} and {high}."))
}

pub(crate) fn count(input: &Value, key: &str, low: usize, high: usize) -> Result<usize, String> {
    input
        .get(key)
        .and_then(Value::u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (low..=high).contains(n))
        .ok_or_else(|| format!("Use a whole-number {key} between {low} and {high}."))
}

pub(crate) fn receipt(format: &str, request: &Value, result: Value) -> Value {
    Value::object([
        ("format", format.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("request", request.clone()),
        (
            "request_sha256",
            sha256_hex(request.encode().as_bytes()).into(),
        ),
        ("result", result),
    ])
}

pub(crate) fn replay(saved: &Value, installed: &[&Pack]) -> Result<Option<Value>, String> {
    compare_replay(saved, installed, 0.0)
}

#[cfg(target_os = "macos")]
pub(crate) fn replay_for_native_review(
    saved: &Value,
    installed: &[&Pack],
) -> Result<Option<Value>, String> {
    // Keep input digests and structure exact while permitting numeric roundoff
    // between the process that wrote the receipt and the native viewer.
    compare_replay(saved, installed, 1e-12)
}

fn compare_replay(
    saved: &Value,
    installed: &[&Pack],
    roundoff: f64,
) -> Result<Option<Value>, String> {
    let Some(workflow) = WORKFLOWS
        .iter()
        .find(|entry| Some(entry.format) == saved.get("format").and_then(Value::text))
    else {
        return Ok(None);
    };
    let result = workflow.run(field(saved, "request")?, installed)?;
    for key in ["format", "request_sha256", "result"] {
        let expected = field(saved, key)?;
        let actual = field(&result, key)?;
        if let Some(path) = crate::project::difference(Some(expected), Some(actual), roundoff) {
            return Err(format!(
                "{} differs from replay at {key}{path}.",
                label(saved, "format")?
            ));
        }
    }
    Ok(Some(result))
}
