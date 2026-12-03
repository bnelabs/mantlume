# Isotope Geochemistry & Cosmogenic Exposure

Palikoi implements zero-dependency stable, radiogenic (Sr–Nd–Pb, York 2004 isochron, DePaolo AFC), and cosmogenic ($^{10}\mathrm{Be}$/$^{26}\mathrm{Al}$) geochemistry engines in `src/isotopes/` with CLI, MCP, native Core Graphics chart inspection, and SVG/PNG figure export in `palikoi-paper`.

## Stable Isotopes (`palikoi isotopes stable`)

`palikoi isotopes stable INPUT.json` (`analyze_stable_isotopes`, `palikoi-stable-isotopes/1`) evaluates:

- **Scale conversions & GMWL excess**: Exact $\mathrm{VSMOW} \leftrightarrow \mathrm{VPDB}$ oxygen conversion ($\delta^{18}\mathrm{O}_{\mathrm{VSMOW}} = 1.03091\,\delta^{18}\mathrm{O}_{\mathrm{VPDB}} + 30.91$; Coplen et al. 1983), Craig (1961) deuterium excess ($d = \delta\mathrm{D} - 8\,\delta^{18}\mathrm{O}$), and exact $\alpha_{A\text{-}B}$ / $1000\ln\alpha_{A\text{-}B}$.
- **Cited mineral–mineral & mineral–water fractionations**: Evaluates $\alpha(T)$ and inverts apparent equilibration temperatures within strict published bounds (Kim & O'Neil 1997, O'Neil et al. 1969, Matsuhisa et al. 1979, Clayton et al. 1972, Sharp & Kirschner 1994, Chiba et al. 1989, Chacko et al. 1996, Romanek et al. 1992, Kajiwara & Krouse 1971, Majoube 1971). Out-of-domain temperatures are explicitly rejected.
- **Rayleigh vs. closed equilibrium distillation**: Computes residual, instantaneous product, and cumulative product deltas together with closed-system mass-balance residuals across specified fractions $f \in (0, 1]$.
- **Taylor (1977) water–rock exchange**: Evaluates both closed-system and open-system trajectories for $W/R$, dual-isotope $\delta\mathrm{D}$–$\delta^{18}\mathrm{O}$ curves, and closed/open $W/R$ inversions from measured final rock $\delta$.
- **Clumped isotopes ($\Delta_{47}$)**: Supports `anderson-2021` (I-CDES default), `petersen-2019`, and `kelson-2017` calibrations with analytical uncertainty propagation and parent-water $\delta^{18}\mathrm{O}_{\mathrm{VSMOW}}$.

## Radiogenic Sr–Nd–Pb & DePaolo AFC (`palikoi isotopes radiogenic`)

`palikoi isotopes radiogenic INPUT.json` (`run_radiogenic_isotopes`, `palikoi-radiogenic-isotopes/1`) calculates:

- **Decay-corrected initial ratios & model ages**: $^{87}\mathrm{Sr}/^{86}\mathrm{Sr}_i$ (Villa et al. 2015 default or Steiger & Jäger 1977), $^{143}\mathrm{Nd}/^{144}\mathrm{Nd}_i$, $\varepsilon_{\mathrm{Nd}}(t)$ relative to Bouvier et al. (2008) or Jacobsen & Wasserburg (1980) CHUR, one-stage $T_{\mathrm{DM}}$ (Goldstein et al. 1984), two-stage crustal $T_{\mathrm{DM2}}$, and DePaolo (1981) quadratic depleted-mantle comparison.
- **Stacey–Kramers (1975) two-stage terrestrial Pb evolution**: Evaluates forward growth curves (`pb_curve_ages_ma`) across Stage 1 ($4570\text{–}3700\ \mathrm{Ma}$) and Stage 2 ($3700\text{–}0\ \mathrm{Ma}$) and inverts Stage 2 model ages, $\mu_2$, and $\kappa$ ($\mathrm{Th}/\mathrm{U}$).
- **Binary hyperbolic mixing & DePaolo (1981) isotopic AFC**: Computes mixing curves and couples directly to `src/magma.rs::remaining_element` for exact AFC elemental/isotopic evolution and mass-closure residuals, plus an embedded $\varepsilon_{\mathrm{Nd}}(t)$ vs. $^{87}\mathrm{Sr}/^{86}\mathrm{Sr}_i$ SVG.

## York (2004) Correlated-Error Isochrons (`palikoi isotopes isochron`)

`palikoi isotopes isochron INPUT.json` (`run_york_isochron`, `palikoi-york-isochron/1`) delegates to the shared exact solver in `src/geochronology/concordia.rs::york_detailed`:

- Computes slope, intercept, correlated $1\sigma$/$2\sigma$ uncertainties, slope–intercept covariance, $\chi^2$, MSWD, $\chi^2$ $p$-value, Model-3 inflated uncertainties ($\sqrt{\max(1, \mathrm{MSWD})}$), and per-point adjusted $x_i$ and residuals.
- Supports `generic`, `rb-sr`, `sm-nd`, `lu-hf`, and `pb-pb` age conversions and exports `isochron_svg` with $2\sigma$ error ellipses and 95% confidence envelope.
- Verified to `< 1e-6` against the York et al. (2004) Table I 10-point Pearson benchmark.

## Cosmogenic Exposure & Burial (`palikoi isotopes cosmogenic`)

`palikoi isotopes cosmogenic INPUT.json` (`run_cosmogenic_exposure`, `palikoi-cosmogenic-exposure/1`) computes:

- **Lal (1991) / Stone (2000) atmospheric-pressure scaling**: Standard atmosphere pressure conversion $P(z)$, linear interpolation of Table 1 spallation and muon polynomials across $|\phi| \in [0^\circ, 60^\circ]$, and Borchers et al. (2016) SLHL production in quartz ($^{10}\mathrm{Be}$ and $^{26}\mathrm{Al}$) with sample thickness, density, and topographic shielding corrections.
- **Exposure ages, steady erosion & burial dating**: Inverts simple exposure ages and steady-state erosion rates ($\mathrm{m/Ma}$) across spallation ($\Lambda = 160\ \mathrm{g/cm^2}$), slow negative muons ($\Lambda = 1500\ \mathrm{g/cm^2}$), and fast muons ($\Lambda = 4320\ \mathrm{g/cm^2}$). When $^{26}\mathrm{Al}$ is supplied alongside $^{10}\mathrm{Be}$, classifies banana-diagram zone and solves two-nuclide pre-exposure + complete-burial ages.
- **Pack-bound terrain elevation lookup**: Optionally resolves missing `elevation_m` values from installed DEM/grid pack layers (`elevation_pack`, `elevation_layer`). [Frontier methods](Frontier-Methods.md) · [Geochronology](Geochronology.md) · [Agent integration](Agent-Integration.md)
