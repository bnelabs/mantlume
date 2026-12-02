# Geological timescale

TelluDeck bundles the Earth International Chronostratigraphic Chart, ICS 2026/06. The offline lookup includes 179 units across the chart's ranks, their numeric boundaries in Ma, published uncertainties, hierarchy, and ratification markers. Chart colors are from the source vocabulary. The display uses the nominal ages for selection and shows the published age margins and approximate boundary marks. [ICS chart](https://stratigraphy.org/chart/) · [June 2026 update](https://stratigraphy.org/news/156) · [Cohen et al. (2025)](https://doi.org/10.18814/epiiugs/2025/025001)

## Read time in a coupled project

Open a saved Whetstone Lake project and choose **View simulation**. The upper ribbon locates the modeled span within Earth's eons. The lower ribbon uses that run's actual absolute ages. Click or drag in the lower ribbon, the pressure–temperature plot, phase amounts or extraction chart. The same modeled step is selected across all four views. The slider and **Previous** and **Next** buttons provide keyboard access to the step, and the selected values can be read and copied from the results area. **Show measured assay on map** returns to the study location. **Open linked simulation** returns to the selected step.

Both released Whetstone paths span 1061–1006 Ma in the Stenian Period of the Mesoproterozoic Era. Their age and elapsed-time scales use the project's specified burial history. The map links to the measured JFW-26 assay and the saved survey polygon. [Whetstone transect method and field evidence](Coupled-Transect.md)

The Atlas **Plate motion tracks** timeline shows the ICS periods that intersect its existing 0–120 Ma range. As you scrub, TelluDeck reads the containing chart unit at the selected age. The chart supplies age context for the trajectories displayed on the present-day map. [Plate source and spatial interpretation](Methods.md#plate-trajectories-and-spatial-interpretation)

## Compare a measured age with the chart

Selecting a Macrostrat polygon or a single PBDB collection shows the reported older and younger bounds above the shared ICS period and age ribbons. Macrostrat map ages retain their source interval fields. The PBDB ribbon spans the available bounds of the occurrences returned on that page. Expand the collection to read the bounds of each occurrence. [Publisher presets](Literature-Sources.md#earth-survey-fossil-and-engineering-presets)

Select a point from a dated specimen layer or choose **Dated specimens** below the map. TelluDeck centers the chart on the reported age and displays the 2σ measurement range above the ICS epochs and ages. The inspector gives the nominal chart age, dating method and analyzed material. For example, Lake Van specimen `08-112` is 5.27 ± 0.13 Ma. Its nominal age is Zanclean and its 2σ range extends across the 5.333 Ma boundary into the Messinian. The chart assignments derive from the shared ICS edition every time the record is displayed. [North Lake Van source and preparation](Atlas-Packs.md#north-lake-van-dated-specimens)

## CLI and MCP

```sh
telludeck timescale
telludeck timescale 1061
telludeck timescale 247
```

The output carries the source edition and raw RDF digest. The `context` array runs from the broadest matching unit to the most specific one. At a shared nominal boundary the selection starts the younger interval. A gap or ambiguous overlap at a finer rank leaves the lookup at the last unambiguous parent, as at 23.035 Ma between the source's 23.04 Ma base of the Miocene and 23.03 Ma base of the Aquitanian. The chart's numeric estimates remain subject to revision. The MCP `earth_timescale` tool accepts the same optional `age_ma` argument.

## Attribution and reproducibility

© International Commission on Stratigraphy, 2026. The bundled adaptation uses the English terms, numeric bounds, uncertainties, hierarchy, and colors of the pinned chart RDF under CC BY 4.0. The preparation tool derives English positional labels such as “Upper Pleistocene” from source identifiers where the RDF supplies no English name. `tools/prepare_timescale.py` checks the upstream SHA-256 before converting the table. The Rust app reads the generated JSON with the standard library. [Pinned RDF](https://github.com/i-c-stratigraphy/chart/blob/6c565a046be6b2e8e9a9a7c59251e8c4991bd1af/chart.ttl) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
