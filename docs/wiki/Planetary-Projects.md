# Apollo 15 and Curiosity projects

## Craters, diffraction and spectra

`palikoi planetary csfd INPUT.json` fits differential crater counts over a declared area. The built-in lunar option uses the Neukum production shape and chronology, with Poisson counting intervals. A second model can supply cited coefficients explicitly. A candidate break in crater counts requires independent geomorphic interpretation. [Neukum, Ivanov and Hartmann (2001)](https://elib.dlr.de/18259/)

The built-in `mars-hartmann-daubar-michael-2013` model uses the pinned Craterstats production and chronology tables. Binning the publisher's Pickering crater counts over 0.25–16 km gives 0.846 Ga with a 0.724–0.982 Ga counting interval. The interval describes crater counting under the selected chronology and area. [Hartmann and Daubar (2017)](https://doi.org/10.1111/maps.12874) · [Michael (2013)](https://doi.org/10.1016/j.icarus.2013.07.004) · [Craterstats source](https://github.com/ggmichael/craterstats)

The Apollo 15 control uses Werner et al.'s count of 256 craters from 0.2–1.0 km across the rounded 330 km² Mare Imbrium survey area. The example fits the integrated count as one diameter bin. Both runs give N(1) = 2.185 × 10⁻³ km⁻², close to the published 2.23 ± 0.12 × 10⁻³ km⁻². The Neukum chronology gives **2.60 Ga** with a **2.30–2.91 Ga** counting interval. Substituting Werner et al.'s published age law gives **3.12 Ga** with a **2.79–3.34 Ga** counting interval for the same density. The paper's **3.281 ± 0.012 Ga** age from returned olivine-normative basalts falls inside that interval. Apollo 15 contributed to the fit of the revised age law. The two runs quantify the sensitivity to the chronology choice, with Poisson counting uncertainty for the supplied single bin. [Neukum input](../../examples/apollo15-crater-counts.json) · [Werner input](../../examples/apollo15-crater-counts-werner.json) · [Werner, Bultel and Rolf (2023), §4 and Table A1](https://doi.org/10.3847/psj/acdc16)

`palikoi crystal xrd INPUT.json` calculates indexed reflections from CIF cell vectors, fractional sites and symmetry operations. The request sets a wavelength and angular range. The bundled 98-element neutral-atom coefficient table covers the calcite standard and general mineral sites. The CIF must provide explicit operations for a nontrivial symmetry group. [Waasmaier and Kirfel (1995)](https://doi.org/10.1107/S0108767394013292) · [DABAX coefficient source](https://github.com/oasys-kit/DabaxFiles/blob/main/f0_WaasKirf.dat)

`palikoi spectra unmix INPUT.json` fits nonnegative coefficients for spectra on the same wavelength grid. The result retains residuals and the endmember scales.

`palikoi spectra mgm INPUT.json` fits absorption bands and a continuum to measured reflectance. Brown RELAB's Shergotty B spectrum gave 0.00351 RMSE in log reflectance, with the four pyroxene-band centers near 0.915, 1.023, 1.908 and 2.271 µm. The initial band windows for that fit came from the distributed Shergotty reference. An exploratory visible fit to the calibrated SuperCam Hastah Tsaadah product reached the zero-strength bound, so that window supplies no resolved absorption in the chosen model. [Brown RELAB MGM examples](https://sites.brown.edu/relab/mgm/) · [NASA PDS flight product](https://pds-geosciences.wustl.edu/m2020/urn-nasa-pds-mars2020_supercam/data_calibrated_spectra/sol_00087/scam_0087_0674660550_120_cp3_scam01087_hastah_tsaadah_______01p03.xml)

The Dourbes positive control uses one sol 278 SuperCam observation in the mission report's broad 0.8–1.8 µm absorption region. The input averages 10 nm bins from the CP3 corrected visible and CP2 atmosphere-corrected infrared products over 0.65–0.83 and 1.32–1.86 µm. The broad fitted band has strength −0.778 in log reflectance. Its residual RMSE is 0.0106, compared with 0.1621 for the same continuum family without a band. The fitted center at 1.145 µm lies in the gap between instrument channels and depends on the chosen band shape. [Dourbes input](../../tests/fixtures/supercam-dourbes-mgm.json) · [Mars 2020 initial reports, Brac Figure 19](https://pds-geosciences.wustl.edu/missions/mars2020/Mars%202020%20Initial%20Reports%20Volume%201%20Release%202.2.pdf) · [NASA PDS products](https://pds-geosciences.wustl.edu/m2020/urn-nasa-pds-mars2020_supercam/data_calibrated_spectra/sol_00278/)

## Jezero and Nili Planum

The Jezero pack preserves 1,304 map-unit polygons, 2,496 contacts, 382 linear features and 285 surface features from Sun and Stack's USGS Scientific Investigations Map 3464 at 1:75,000. Each layer retains its original attributes. The recipe converts the original Mars 2000 transverse Mercator features directly to east-positive longitude and latitude. Use **Manage layers** to view the geometry over the orbiter mosaic. The GIS readme reports offsets of about 100–200 m relative to imagery controlled for Mars 2020. [USGS map, GIS archive and readme](https://pubs.usgs.gov/sim/3464/)

Extract `Nili.gdb` from the published `sim3464_database.zip` into the source directory. The archive was last modified 2020-12-03 and is 349,336,873 bytes. Run the GIS preparation tool and verify the new folder before installing it through **Browse atlas packs → Jezero and Nili Planum**.

```sh
python tools/prepare_atlas.py SOURCE_DIR OUTPUT_DIR tools/recipes/mars-jezero-nili-75k.json
palikoi atlas verify OUTPUT_DIR --preset mars-jezero-nili-75k
palikoi atlas inspect OUTPUT_DIR 18.4447 77.4508
```

**Explore planetary imagery → Mars · Jezero · Perseverance** opens a close view in the 25 cm HiRISE orthomosaic. The geology and the image retain their distinct registrations. **Explore planetary imagery** also opens the 50 cm lunar mosaics around Apollo 15 and 17. [Planetary imagery sources](Data.md#planetary-site-imagery)

## Offline Apollo and Curiosity workflows

Extract the two version 1.0.0 regional packs, register them under **Offline layers**, and use **Import** to open either saved project. Palikoi rechecks the mapped unit and assay, samples the pinned elevation layer at the stated position, and repeats the simulation. The native window centers on the assay. The **Open linked simulation** control gives access to the calculation inputs. [Palikoi 0.2.1 downloads](https://github.com/bnelabs/palikoi/releases/tag/v0.2.1)

| Project | Geological context | Elevation at the assay map location | Chemistry |
| --- | --- | --- | --- |
| Apollo 15 basalt 15555, Hadley Rille | USGS I-723 landing-site plate, Mare material (`EIm`), feature `173`, 1:50,000 | −1,908.8125 m relative to the 1,737,400 m lunar sphere | Ten trace elements in ppm, measured by instrumental neutron activation on returned basalt |
| Curiosity Jake_M-JM1, Bradbury Rise | Hummocky Plains (`HP`), trace feature `1` from the published Gale map | −4,508.08 m relative to the MOLA areoid at the rover origin | Calibrated APXS oxide weights and individual statistical precision estimates |

## Moon

The pack includes the 176 original polygons in the digital USGS landing-site plate. The map records a pre-mission interpretation of the local bedrock and surfaces. Samples `15555` and `15556` have distinct collection points at Hadley Rille Station 9A. The Apollo Analyst’s Notebook registers the points to lunar imagery and retains point IDs `232` and `222`. NASA SP-289 Figure 5-115 documents their hand-specimen collection sites. Position error and uncertainty for the selected INAA columns were unreported. The pack retains source coordinates and the analytical column identifiers. [USGS map](https://doi.org/10.3133/i723) · [Apollo Analyst’s Notebook map](https://an.rsl.wustl.edu/apollo/map/apMap.aspx?m=15) · [Station record](https://an.rsl.wustl.edu/apollo/data/A15/resources/A15_psr.pdf#page=175) · [Compendium 15555](https://www.lpi.usra.edu/lunar/samples/atlas/compendium/15555r.pdf) · [Compendium 15556](https://www.lpi.usra.edu/lunar/samples/atlas/compendium/15556r.pdf) · [Original INAA study](https://doi.org/10.1029/2000JE001368)

The quantitative terrain uses all `2984 × 10673` cells in PDS product `NAC_DTM_APOLLO15_2_E260N0036` v1.9. The centers, 5 m native sampling and missing cells are preserved. It is a lunar equirectangular product with a 26° standard parallel and a 180° central meridian. The stored samples use 0.0625 m increments, with up to 0.03125 m of encoding error. The map and topography each have their own coverage. This pack covers the landing site and one camera-derived strip of surrounding terrain. [PDS IMG and label](https://data.lroc.im-ldi.com/lroc/view_rdr_product/NAC_DTM_APOLLO15_2_E260N0036)

The replay uses the measured 15555 bulk and coefficients for clinopyroxene and pigeonite from lunar analogue experiment CHV-E282. The two pyroxene weights are the reported 34.2 and 17.8 relative modes divided by their sum. At a prescribed melt fraction of 0.10, an independent decimal evaluation gives 10.3163470943 ppm Yb in equilibrium batch melt and 12.3860934886 ppm in aggregate fractional melt. Each Yb result agrees within 7 × 10⁻¹⁵ ppm. The model explores what the selected coefficients would do to the measured rock chemistry with prescribed modes, water-independent coefficients and melt fraction. [Lunar experimental data, Tables 2 and 4](https://doi.org/10.1007/s00410-024-02118-z) · [Trace redistribution methods](Methods.md)

## Mars

The pack includes nine selected contours across the six terrain types mapped by the Curiosity team in Figure 1B. The source GIS was unavailable in the public paper and supplement. The reproducible contour fixture records the image frame and four published tick marks used to register the selected shapes. The plot scale is about 35 m per pixel in the 144 dpi rendering. Intersection near map symbols and contacts is approximate. Untraced areas are blank. Schmidt et al. independently place the Jake_M float locality on Hummocky Plains and describe its relationship to nearby outcrop. These polygons represent geomorphic context. [Published Gale map](https://doi.org/10.1126/science.1242777) · [NASA-hosted paper and supplement](https://ntrs.nasa.gov/citations/20150008374) · [APXS locality, Fig. 1](https://doi.org/10.1002/2013JE004481) · [Registration and traced contours](https://github.com/bnelabs/palikoi/blob/main/tests/fixtures/gale-grotzinger2014.json)

All three PDS weight-percent products for Jake_M are included. Each record retains the product ID and label, PDS product sol, motion counter, reported statistical precision, and total iron as FeO. Schmidt et al. report zero standoff for all three analyses, corresponding to a nominal 17 mm APXS footprint. Their table gives sol 47 for the nighttime observation archived by PDS under sol 48, and the record preserves both. JM1, JM2 and JM2n share PLACES DEM v2 site 4 drive 2100. These analyses describe two spots on the same float rock. The plotted point marks the rover origin because the spot offset in geodetic coordinates was unavailable. The chemistry contains contributions from surface dust. [APXS instrument and observations](https://doi.org/10.1002/2013JE004481) · [PDS calibrated data](https://doi.org/10.17189/rrmc-dg75) · [Navigation table](https://planetarydata.jpl.nasa.gov/img/data/msl/msl_places/data_localizations/localized_pos_demv2.csv) · [Dust effects](https://doi.org/10.1029/2018JE005553)

The elevation layer is a `2048 × 2048` native window from the 1 m `MSL_Gale_DEM_Mosaic_1m_v3` product, starting at zero-based column `17793` and row `26234`. The encoded heights use 0.01 m increments, with up to 0.005 m of encoding error. The preparation tool verifies the original unscaled float32 window before encoding. Coverage ends at the edge of Bradbury’s 2.048 km square. [USGS PDS Annex mosaic](https://astrogeology.usgs.gov/search/map/mars_msl_gale_merged_dem_1m)

The Mars model allocates an anhydrous CIPW norm with ferric fractions of 0 and 0.15. It excludes SO₃, Cl, Ni, Zn and Br and adds the oxygen associated with the iron split before normalizing weights. The algorithm allocates Fe–Ti–Cr oxides, apatite and feldspar, then allocates Mg, Fe and Mn across the ferromagnesian norm. Silica deficit moves hypersthene toward olivine and then albite toward nepheline. Alkali excess and more silica-deficient families lie outside this implementation. The mass fractions quantify the stoichiometric norm. The selected JM1 PDS assay gives 18.40 and 17.28 wt% normative nepheline. A separate benchmark on the paper’s normalized three-spot average reproduces all nine listed phase groups within 0.060 weight percentage points and plagioclase An within 0.028 mole percentage points. [Stolper et al., Table 1](https://doi.org/10.1126/science.1239463) · [Benchmark inputs and values](https://github.com/bnelabs/palikoi/blob/main/tests/fixtures/mars-jake-m-stolper2013.json)

## Reproduction

```sh
export PALIKOI_ATLAS_PACKS=/path/to/moon-apollo15-hadley:/path/to/mars-gale-bradbury
palikoi project assays
palikoi project save examples/apollo-15555-project-setup.json /tmp/apollo-15555.json
palikoi project save examples/gale-jake-m-project-setup.json /tmp/gale-jake-m.json
palikoi project open /tmp/apollo-15555.json /tmp/apollo-replayed.json
palikoi project open /tmp/gale-jake-m.json /tmp/gale-replayed.json
```

`tools/prepare_planetary_packs.py` documents and checks exact source filenames and hashes. Request `f=json`, `where=1=1`, `outFields=*`, and `returnGeometry=true` from I-723 layer 64 and save the publisher response as `imap723-64.geojson.esri`. For the Apollo points, query the sample layer with `where=FileNames IN ('15555','15556')`, `outFields=*`, and `f=json` and save as `apollo-15-assay-locations.json`. Use the quantitative LROC `.IMG`, the three APXS `.csv` and `.lbl` pairs and the PLACES DEM v2 positions table. The preparation tool works with the existing GIS environment. It can read the native USGS DEM window over HTTP ranges or from a local copy supplied through `--gale-mosaic`. Palikoi opens the resulting packs directly. [Pack preparation](https://github.com/bnelabs/palikoi/blob/main/tools/prepare_planetary_packs.py)

The verification tool compares six terrain controls with samples drawn independently from the publisher grids, checks the two uncovered controls, and repeats both calculations with the same linked records. Both reopened files matched their saved versions byte for byte while network calls were denied. [Verification tool](https://github.com/bnelabs/palikoi/blob/main/tools/validate_planetary_projects.py) · [Pack and verification downloads](https://github.com/bnelabs/palikoi/releases/tag/v0.2.1)
