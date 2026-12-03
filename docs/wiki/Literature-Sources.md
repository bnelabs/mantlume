# Literature and public data sources

Open **Data sources → Browse public databases** to find publishers and archives by coverage and record level. The catalog includes Earth surveys, NASA PDS and Solar System Treks, ESA's Planetary Science Archive, JAXA DARTS, GEOROC, EarthChem and the global zircon database. The catalog is also available through `palikoi atlas sources` and the local MCP tool `list_geology_sources`.

Catalog responses use `palikoi_import` for the instructions for bringing a source into the workbench.

## Collect selected records

- **Geoscience Australia.** Choose interpreted specimen ages, Lu–Hf specimen summaries, or individual Lu–Hf analyses. Select a state or territory, or all of Australia. Review the returned page or a single record, copy metadata, save the unchanged publisher JSON, or add the selected points as an offline layer. Interpreted ages appear in **Dated specimens** and on the ICS timescale. Lu–Hf layers retain isotope ratios, model ages and analytical assumptions at their sample locations. The app draws uncertainty bars only for declared 1σ or 2σ age errors and retains the archive’s stated confidence for other records. Elevations, borehole depths and positional uncertainty use metres. Elevation retains the Australian Height Datum. [Geoscience Australia service and data definitions](https://www.ga.gov.au/scientific-topics/disciplines/geochronology)
- **NASA PDS.** Choose the Perseverance SuperCam collection index, individual calibrated spectra products, or the LRO Diviner calibrated radiance collection index. Browse record IDs, instruments, processing and file metadata. Open the PDS4 label or individual original data files where the registry provides HTTPS links. Save the response for offline inspection. The archive retains the original product units and coordinate definitions. [PDS API](https://nasa-pds.github.io/pds-api/guides/search/endpoints.html) · [Perseverance SuperCam archive](https://doi.org/10.17189/1522646) · [LRO Diviner archive](https://pds-geosciences.wustl.edu/missions/lro/diviner.htm)

The Australian and PDS request size can be 25, 100 or 250 records. An Australian query can request the next page. **Open a saved publisher response** reuses the same picker offline. The CLI prints a bounded request, validates a saved response and can turn Australian data into an offline pack with the source response SHA-256. The optional `ROW` argument to `import-source` selects one displayed item by its one-based index.

```sh
palikoi atlas source-query au-interpreted-ages WA 25 0
palikoi atlas source-report au-interpreted-ages publisher-response.json
palikoi atlas import-source au-interpreted-ages publisher-response.json wa-ages earth-wa-ages
palikoi atlas feature wa-ages au-interpreted-ages 1
```

## Earth survey, fossil and engineering presets

Choose **Collect records from the publisher** to set the record level and coverage. Review the selected page and its terms before adding the page or a selected feature as an offline layer. Use **Manage layers** to control visibility and **Inspect source records…** on the map to reopen the selected source information. Each pack contains the exact response, its SHA-256 and the query URL when known.

| Product | Starting coverage and interpretation |
| --- | --- |
| **Macrostrat mapped strata** | Grand Canyon at 36.061° N, 112.116° W, with the publisher's `large` category selected. Polygon 2202009 is the Kaibab Formation from USGS map I-2688, nominally 1:100,000. The response's 298.9–272.95 Ma bounds are shown against the ICS chart. The original source ID, compilation and chart fields, and survey citation stay with the polygon. Use **Stratigraphic columns** and **Original map sources** for separately selectable publisher metadata. The **Macrostrat map tiles** display supplies visual context, with its own metres-per-tile-pixel readout. [Macrostrat service](https://macrostrat.org/docs/data-services) · [USGS original map](https://doi.org/10.3133/i2688) |
| **PBDB fossil collections** | A 10-occurrence Jurassic Dorset page becomes one point for Ringstead collection `col:1612`. Expand the collection to read each taxon, original formation, age bounds and cited reference. The collection's age ribbon spans the returned occurrence bounds. The source `__` precision code leaves positional accuracy unreported. The API payload declares CC0 and the original references remain attached. [PBDB API](https://doi.org/10.1017/PAB.2015.39) |
| **BGS onshore borehole index** | The Westminster box includes `TQ27NE59`, which reports a 9 m borehole length and ±10 m positional precision. Keep the British National Grid fields, source precision and missing/confidential codes, plus scan and AGS links where listed. The shared section workflow plots the reported length at each projected position. [BGS index and attribution](https://www.bgs.ac.uk/datasets/boreholes-index/) · [Index depth codes](https://mapapps2.bgs.ac.uk/geoindex_layer_help/Borehole_scans.htm) |
| **BGS regional engineering bedrock** | The Westminster page includes feature 14, which the 1:1,000,000 survey classifies as `Fine Soil and Coarse Soil 8:1`. Use the generalized polygons for regional context. Site properties require the checked log and local measurements. [BGS engineering geology layer](https://map.bgs.ac.uk/arcgis/rest/services/GeoIndex_Onshore/engineering_geology/MapServer/3) |
| **USGS global seismicity (FDSN)** | `26.0,35.5,45.0,42.5` covers Türkiye / Anatolia and the Aegean (`M >= 3.0`), retaining event ID, magnitude, magnitude type, depth (km), origin timestamp, and USGS catalog link. Also available directly from **Grab map data for current view…**. [USGS FDSN Event API](https://earthquake.usgs.gov/fdsnws/event/1/) |
| **USGS Quaternary fault traces** | The Santa Cruz Mountains page includes trace 899 on the San Andreas fault zone, section `d`. It retains the 1:24,000 mapped scale, historic activity class, inferred linework and mapped certainty. These are present-day source traces. [Quaternary faults and archived reports](https://www.usgs.gov/programs/earthquake-hazards/earthquake-geology) |
| **BGS rock specimens** | Use BRITROCKS sample ID `113799` for Kinnairdy or enter a map box to browse rock samples with image records. Each point retains its registration, original map precision and specimen link. The Kinnairdy source and the linked West Buchan study offer the checked plane- and cross-polarized images of S93839. [BRITROCKS record](https://webapps.bgs.ac.uk/data/britrocks/britrocks.cfc?method=viewSamples&sampleId=113799) · [Image terms](https://www.bgs.ac.uk/information-hub/photos-and-images/) |

The historical TQ27NE59 scan records 30 ft 0 in, approximately 9.14 m. The index section keeps the index's 9 m field. The catalog also links the USMIN indium release and the California Geological Survey's statewide fault overview with its separate scale and copyright. [TQ27NE59 original log](https://api.bgs.ac.uk/sobi-scans/v1/borehole/scans/items/587322) · [USMIN indium release](https://www.usgs.gov/data/indium-deposits-united-states) · [California map metadata](https://maps.conservation.ca.gov/cgs/metadata/GDM_006_FAM_750k_v2_metadata.html)

The new paginated Earth requests offer 10, 25, 100 or 250 publisher rows. Fossil grouping applies within the retrieved page. An import of one displayed collection retains every occurrence for that collection in the page.

```sh
palikoi atlas source-query macrostrat-map '36.061,-112.116@large'
palikoi atlas source-query usgs-earthquakes '26.0,35.5,45.0,42.5' 100
palikoi atlas source-query pbdb-fossil-collections '-3.1,50.55,-1.7,50.9@Jurassic' 10
palikoi atlas source-query bgs-boreholes '-0.13,51.50,-0.10,51.52' 10
palikoi atlas source-report pbdb-fossil-collections dorset.json
palikoi atlas import-source pbdb-fossil-collections dorset.json dorset-pack dorset --request all 10 0
palikoi atlas feature dorset-pack pbdb-fossil-collections 1612
```

In the macOS app, **Data sources → Grab map data for current view…** and **Data sources → Browse public databases** (including **Türkiye · Earth Sciences Map Viewer** regional presets and **Fetch GeoJSON / OGC API URL into Palikoi…**) pull live map layers directly into Palikoi and auto-save verified packs under `Packs/`.

### GEOROC petrology

Open **GEOROC → Anatolia–Iran Belt · versioned files** to choose the two original CSV files in release 13.0. Download either file at its DOI and import up to 250 rows from a one-based offset. The pack verifies the byte-exact file, applies Windows-1252 decoding, and retains source data IDs, material and preparation codes where supplied, assay units and qualifiers in their original columns, coordinate ranges, and original study citations and DOIs where present. A map marker between coordinate bounds indicates the midpoint of the archive range. Records with unavailable or invalid bounds remain readable by ID. Chemistry stays in the original assay notation for inspection. The derived pack carries the compilation's CC BY-SA 4.0. [Dataset and terms](https://doi.org/10.25625/RZZ9VM) · [Part 1](https://doi.org/10.25625/RZZ9VM/TYTZNE) · [Part 2](https://doi.org/10.25625/RZZ9VM/HHXLII)

```sh
palikoi atlas import-georoc ORIGINAL.csv west-anatolia-pack west-anatolia 1 25
palikoi atlas feature west-anatolia-pack georoc-anatolia-iran 1013602
```

## Researcher and dataset inventory

Open **Data sources → Search literature and cited measurements**. **Browse and search ranked researchers** supports name, institution, ORCID, subfield and `rank:N`. A profile exposes publication citations and linked datasets. **Browse and search cited datasets** searches by title, DOI, creator, publisher or terms and shows the exact publisher relationship and review status.

The OpenAlex snapshot of 2 December 2026 ranks 500 researchers whose leading indexed topic falls in Earth Surface Processes, Geochemistry and Petrology, Geology, Geophysics, Paleontology, or Space and Planetary Science. It uses total career citations in OpenAlex across disciplines, with the OpenAlex author ID breaking ties. Up to three highly cited papers with a DOI per researcher yielded 1,496 researcher–paper links and 1,087 distinct papers. Eligibility and topic assignment follow the dated OpenAlex index. [OpenAlex](https://openalex.org/) · [Frozen inventory](../../assets/geology-literature-screen-2026-12.json)

The screen queried all 1,087 paper DOIs for exact, directional DataCite relationships and identified 155 distinct dataset DOIs. Each record preserves the repository's creators, publisher, date, attribution, available version and formats, rights statement, and the relationship to each screened paper. A relationship can connect a paper that describes a method with a dataset produced by different authors. The Toluca table's CC BY 3.0 terms were verified against the original file. The repository reports open terms for 86 other records, which still need file-level review. Another 68 have incomplete or unclear reuse information. Their metadata and links remain available for inspection. [DataCite relationship definitions](https://support.datacite.org/docs/contributing-citations-and-references)

## Measurements used in Palikoi

- **Zircon chronology.** The exact DOI join to Wu, Fang and Ji v2.1 matched 24 bibliography records. Sixteen contained georeferenced isotope dates satisfying the import criteria. The optional 1.1.0 pack has 21,789 isotope-specific observations in 16 selectable layers. Multiple isotope dates may come from one spot, and many share a location. Each row retains its isotope system, source worksheet record and analytical fields, normalized age and uncertainty, precision and original citation. The app shows 2σ where the compilation provides a usable standardized 1σ error. Coordinates are transcribed archive degrees displayed as WGS84, with the archive's record-level datum and positional accuracy unspecified. Use the underlying study for interpretation of inherited or discordant dates. [Versioned archive and CC BY 4.0](https://doi.org/10.5281/zenodo.8303076) · [Compilation methods](https://doi.org/10.5194/essd-15-5171-2023)
- **Nevado de Toluca, Mexico.** The 13 source specimens are available offline. Open the PANGAEA record in the dataset picker or choose **Nevado de Toluca** in the literature menu. Select two specimens for a conservative bulk mixing calculation. For mass fraction `f` of the second specimen, each shared concentration is `(1 − f) × first + f × second`. Major oxides use weight percent and trace elements use milligrams per kilogram. The source inspector retains the unmodified row fields, analytical comments and isotope data. The model computes a mass-weighted concentration and makes no estimate of isotope ratios, phase equilibria or geologic history. Charles H. Langmuir is a dataset co-creator. [PANGAEA table and CC BY 3.0](https://doi.pangaea.de/10.1594/PANGAEA.857521) · [Cai et al. primary paper](https://doi.org/10.1016/j.chemgeo.2014.04.002)
- **Mars surface controls.** Two screened MOLA papers link to the numerical elevation grid already used in the optional Mars terrain profile. Values retain metres above the Martian areoid. A Curiosity paper supplies mapping context for the Gale regional pack. The separately archived Jake_M APXS measurement supplies the dry-norm model. [Smith et al. (2001)](https://doi.org/10.1029/2000JE001364) · [MOLA gridded archive](https://doi.org/10.17189/1519460) · [Curiosity geological context](https://doi.org/10.1126/science.1242777)

```sh
palikoi atlas researchers "rank:215"
palikoi atlas literature-datasets "PANGAEA.857521"
palikoi atlas toluca AN160
palikoi experiment examples/toluca-assay-mixing.json
```

The separate Palikoi Data inventory tracks versioned archive and layer digests. Install the extracted zircon pack in **Add local pack…** or set `PALIKOI_ATLAS_PACKS` to its folder for CLI and MCP sessions. The frozen screen is the reproducible input for the derived pack. Run the two search scripts only to collect a new dated snapshot.

```sh
python3 tools/screen_geology_literature.py NEW_SCREEN.json
python3 tools/find_literature_datasets.py NEW_SCREEN.json NEW_RELATIONSHIPS.json
python3 tools/prepare_literature_ages.py ARCHIVE_DIRECTORY assets/geology-literature-screen-2026-12.json AGES.csv REVIEW.json
python3 tools/build_literature_pack.py /path/to/palikoi AGES.csv REVIEW.json OUTPUT_PACK --version 1.1.0
palikoi atlas verify OUTPUT_PACK --preset earth-literature-zircon-ages
```

## Mehmet Keskin’s volcanic ages

The corrected Lake Van study co-authored by Mehmet Keskin supplies 45 coordinate-backed K–Ar specimens in the [North Lake Van atlas pack](Atlas-Packs.md#north-lake-van-dated-specimens). The Erzurum–Kars thesis supplies 18 whole-rock K–Ar ages with 1σ errors, sample IDs, reported locality, unit and lithology, potassium oxide and radiogenic argon measurements. The table gives locality descriptions. These records can be selected offline in **Search literature and cited measurements**, where each age opens its Earth timescale context. The accompanying papers add geological interpretation and report additional geochemistry. The observations cite the original Appendix A table, which was checked at printed page 359. [Keskin (1994)](https://etheses.durham.ac.uk/id/eprint/5883/) · [Keskin, Pearce and Mitchell (1998)](https://doi.org/10.1016/S0377-0273(98)00063-8) · [Keskin et al. (2006)](https://doi.org/10.1130/2006.2409(23)) · [Corrected Lake Van study](https://doi.org/10.1134/S1028334X10110309)

```sh
palikoi atlas literature "10.1029/2000JE001364"
palikoi atlas keskin MK259
```

## Import a dated sample table

Choose **Data sources → Import a dated sample table**. Select a UTF-8 file, confirm its delimiter and decimal mark, and name a new local atlas-pack folder. Georeferenced records appear on Earth and in **Dated specimens**. The record inspector provides a selectable JSON view containing source values and notes. Use **Manage layers** to switch a data source on or off.

| Column | Accepted input |
| --- | --- |
| `sample_id` | A sample or sample-analysis identifier from the publisher |
| `latitude`, `longitude` | WGS84 decimal degrees, north and east positive, at the published precision |
| `age`, `age_unit` | A non-negative age and `yr`, `ka`, `Ma`, or `Ga` |
| `method`, `material` | Dating method and measured material |
| `citation`, `citation_url` | Original publication or data release and its HTTPS DOI or publisher URL |
| `uncertainty`, `uncertainty_basis` | Optional pair in the age unit. Use `1sigma`, `2sigma` or `reported` for other or unspecified bases. The record retains all three bases, and the timeline draws uncertainty bars for 1σ and 2σ. |
| `elevation`, `elevation_unit` | Optional pair in `m`, `km`, `ft` (international foot), or `us-ft` (U.S. survey foot). Include the vertical datum in another column. |

Additional columns remain in the original fields. `archive_url` can identify the data release, and metadata such as `analysis_id`, laboratory, instrument, geologic unit, location precision, coordinate and vertical datums, license and accession can be included with each row. Palikoi stores and displays ages in Ma and elevations in metres. In JSON, normalized numbers use a decimal point without digit grouping, while the original field text stays available. The dated specimen picker shows analysis IDs when supplied and supports searching and paging through the active layers.

Delimiter and decimal mark are chosen explicitly. A semicolon or a tab can separate decimal-comma values. Quote decimal commas within comma-separated CSV. The importer accepts valid western and Indian grouping, spaces and apostrophes as group separators, Arabic decimal and thousands marks, and Arabic-Indic, Persian, Devanagari and fullwidth digits. It reads up to 20,000 records and 16 MiB per table. Split large collections by study, geography or data product to keep each layer independently selectable.

```sh
palikoi atlas import-ages dated-samples.csv new-pack earth-dated-samples semicolon-comma
palikoi atlas verify new-pack
palikoi atlas feature new-pack dated-specimens 1
```
