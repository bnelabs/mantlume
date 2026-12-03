# West Buchan · Kinnairdy–Maunderlea transect

The west Buchan example follows the measured pelite 43945 in a prescribed burial and exhumation scenario. Its field controls come from northeast Scotland. The modeled parcel starts at the Kinnairdy specimen location. The other stations document the geographic transect and the nearby age constraint. [Study map, phase observations and pressure–temperature estimates](https://doi.org/10.1144/jgs2021-040) · [Tables S1–S13](https://doi.org/10.6084/m9.figshare.16515396.v1)

## Field evidence

| Specimen | British National Grid | Observation in the pack |
| --- | --- | --- |
| 43945 · Kinnairdy | NJ611498 | Starting whole-rock assay and mineral assemblage |
| 07-Bu-12A · Kinnairdy | NJ611500 | Nearby monazite analyses and mineral assemblage |
| 43943 · Kinnairdy | NJ611501 | Whole-rock assay and mineral assemblage |
| 07-Bu-13 · Maunderlea | NJ663563 | Whole-rock assay, assemblage and altered cordierite |

The stations lie inside the Southern Highland Group polygon `10489` (`SOHI`) of BGS Geology 625K. The atlas uses the centers of the reported 100 m National Grid cells after OSTN15 conversion to ETRS89. The grid resolution limits specimen placement. The four coastal assays in the same source pack remain separate observations. Their coordinates fall outside the local 625K survey polygons at the coast. [BGS Geology 625K](https://www.bgs.ac.uk/datasets/bgs-geology-625k/) · [Ordnance Survey grid reference system](https://docs.os.uk/more-than-maps/a-guide-to-coordinate-systems-in-great-britain/ordnance-survey-coordinate-systems/national-grid-and-the-osgb36-trf)

The linked map study offers **Nearby BGS thin sections…** for Kinnairdy semipelite S93839, BRITROCKS sample 113799. The plane- and cross-polarized source images are each 1,000 × 662 pixels and the archive reports an approximately 31 mm field of view. The BRITROCKS point carries its own nearest-10-m grid precision. The model starts with the independently sourced 43945 assay. Contains British Geological Survey materials © UKRI 2026. [Specimen record](https://webapps.bgs.ac.uk/data/britrocks/britrocks.cfc?method=viewSamples&sampleId=113799) · [Open Government Licence attribution](https://www.bgs.ac.uk/information-hub/photos-and-images/)

Pattison and Goldsmith place the western staurolite–andalusite schists at approximately 550 °C and 0.35–0.40 GPa. Their 467.2 ± 2.1 Ma combined monazite date uses four western and northwestern Buchan specimens, including 07-Bu-12A about 200 m from the selected assay. Dempster, Hudson and Rogers identify tectonism and cooling around 460 Ma from regional Rb–Sr mica work. The model uses these as regional age constraints. The source record contains individual apparent U–Pb dates and errors alongside their isotope ratios. [Figures 16c, 17 and S5h](https://doi.org/10.1144/jgs2021-040) · [Regional cooling](https://doi.org/10.1144/gsjgs.152.2.0383)

## Scenario inputs

Table S3 reports 9.66 wt% total Fe as Fe₂O₃ and 6.72 wt% separately determined FeO in 43945. Dividing each mass by its molar mass, doubling the total Fe₂O₃ moles to obtain Fe atoms and subtracting the ferrous proportion gives Fe³⁺/ΣFe of 0.22689. Supplementary Document S1 qualifies the precision of the historical ferrous assay. The modeled retained water is an assumed 1.5 g per 100 g dry oxides. The reported 1.76 wt% loss on ignition and 0.14 wt% P₂O₅ remain in the data and outside the modeled bulk. [Table S3](https://doi.org/10.6084/m9.figshare.16515396.v1) · [Assay methods](https://doi.org/10.6084/m9.figshare.16515378.v1)

The prescribed 15.2 Myr scenario starts at 475.2 Ma and 11.2 km. The parcel reaches 14 km at 469.7 Ma, remains there until 467.2 Ma, and reaches 11.1 km by 460 Ma. The 24 km column uses a 925 °C basal boundary chosen to sample the regional pressure–temperature estimate. At each step the thermal column, lithostatic pressure and extraction ledger use the same algorithms as the Whetstone project. Depths, thermal boundary conditions, residence interval and drainage are scenario inputs. [Setup JSON](../../examples/buchan-kinnairdy-coupled-setup.json) · [Model and numerical domain](Coupled-Transect.md#thermal-and-mass-models)

## Comparison and sensitivities

The parcel reaches **541.79 °C at 0.3641 GPa and 466.24 Ma**. At the peak it contains 9.71 wt% andalusite, 7.15 wt% staurolite and 0.47 wt% garnet. Five of the six mineral phases marked present in the specimen's Table S1 were also predicted at the thermal peak above the 0.10 wt% threshold. Sillimanite is observed in 43945 and absent from the calculated peak. The source gives no phase modes for 43945.

| Change to the model | Result |
| --- | --- |
| 0.75 or 4.0 g water per 100 g dry | Peak staurolite shifts to absent or 0.35 wt%, respectively |
| Initial Fe³⁺/ΣFe ±0.05 | Peak staurolite ranges from 6.61 to 7.56 wt% |
| End the deep residence 2.1 Myr earlier or later | Peak temperature ranges from 531.67 to 547.28 °C |
| 6.0 g water per 100 g dry and fluid escape rate of 0, 0.045 or 0.09 Myr⁻¹ | Cumulative fluid extraction of 0, 8.23 or 12.43 g per initial kg |

The reference has no melt or free-fluid extraction. The water-rich cases exercise drainage under deliberately wetter starting assumptions. Across the reference and sensitivities, the maximum independently reconstructed component ledger residual is `1.05 × 10⁻¹⁷ kg` per initial kg, the maximum phase balance residual is `4.31 × 10⁻¹⁰` weight percentage points, and all frames are solved within the current numerical domain. The field data constrain ranges and regional timing. The computed depth and extraction histories represent one parameterized scenario.

The two fluid-escape hypotheses have identical temperature histories at five tested basal temperatures from 890 to 990 °C in the coarse inference control. In the separate 6 g water per 100 g dry positive control, the closed and faster-escape runs give 0 and 12.43 g/kg of extracted fluid with identical peak temperatures. Their peak muscovite differs by 0.30 weight percentage points, and their recovered phase-presence sets are identical. The source gives phase presence for 43945. The observed temperature and phase-presence data in these checks leave the fluid-escape rate unresolved. [Measured assemblage and bulk chemistry](https://doi.org/10.6084/m9.figshare.16515396.v1)

### Heat and garnet sensitivity

Apply the same 100,000 kg/m² parcel loading, 420 °C receiver and 50% isolation fraction as the G2 sensitivity. Retain the Buchan burial settings, initial water and rate coefficients. Modes are modeled wt% of the reactive wet bulk at the peak-temperature frame before that frame's removal. The fine run halves both maximum time steps.

| Case | Peak T (°C) | Staurolite (wt%) | Garnet (wt%) | Sillimanite (wt%) | Sequestered cores (g/kg initial bulk) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Portable reference | 541.787 | 7.151 | 0.473 | 0 | 0 |
| Heat exchange only | 541.785 | 7.151 | 0.473 | 0 | 0 |
| Garnet isolation only | 541.787 | 7.154 | 0.439 | 0 | 0.327 |
| Both | 541.785 | 7.154 | 0.439 | 0 | 0.328 |
| Both with half steps | 542.109 | 7.145 | 0.431 | 0 | 0.396 |

In the combined case the maximum component residual was `1.2248774043654986e-16 kg/kg`. The maximum absolute energy residual was `0.9616129249334335 J/m²` or `1.373732749904905e-9 °C` for one column cell. The half-step residuals were `1.5978429517005122e-16 kg/kg` and `0.4119355855509639 J/m²`. Halving the steps changed the peak by +0.3246 °C. The shift from enabling both terms at the original steps was −0.0018 °C. The sillimanite discrepancy remains in these cases. [V3 inputs and equations](Coupled-Transect.md#optional-heat-exchange-and-garnet-fractionation)

## Run offline

Install the Buchan observation pack and BGS 625K pack, then choose **Simulation → Compare scenarios → West Buchan · Kinnairdy–Maunderlea transect**. Open a saved project with **Import**. The linked plots use the same age, pressure, temperature and inventory selection, and **Show measured assay on map** returns to 43945. The JSON pins both packs, and the three CSV tables share a step index. [Prepare the Buchan pack](Atlas-Packs.md#buchan-metamorphic-specimens) · [BGS 625K atlas download](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.2)

```sh
python3 -B tools/validate_buchan_transect.py PALIKOI BUCHAN_PACK BGS_PACK OUT_DIR
```
