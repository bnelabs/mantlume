# Offline atlas packs

Download the application and the packs for the areas you work on. The app and each data archive are versioned independently. Keep the extracted folders anywhere readable by the application. [Current app and Ontario pack](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0) · [Additional Earth survey packs](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.2) · [Global packs](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.1) · [Apollo 15 and Curiosity](https://github.com/bnelabs/palikoi/releases/tag/v0.2.1)

1. Extract each `.tar.gz` archive. Keep `manifest.json` and its layers together. The two optional Australian packs expand to about 2.5 GiB together.
2. Open Palikoi, choose **Import**, and select the extracted pack directory or its manifest.
3. Choose **Offline layers** to enable geological units, contacts, faults or other overlays. The map shows the active source layers as you zoom. Click a coordinate and open **Offline source records** to see the original attributes and their source metadata.
4. Reopen Palikoi with the packs in the same folders. The app saves their locations in a small settings file. An imported pack opens entirely from local files.

The development build calls this control **Data sources**. **Browse atlas packs** shows the publisher, scale, coverage, and download page when available. Select an extracted pack from the chosen entry to verify its identity and focus the map. **Add local pack** accepts a valid Palikoi pack folder or manifest. **Manage layers** toggles or detaches installed layers. **Browse public databases** lists record levels, available metadata and acquisition links. **Import a dated sample table** creates a new local pack from a cited CSV or TSV. [Dated sample format and literature sources](Literature-Sources.md)

The interface uses display colors chosen by Palikoi. At world zoom it simplifies the drawing to keep navigation responsive. The inspector uses the retained source-resolution geometry, including polygon holes and multipart features. Where several mapped units overlap, the detailed record retains the matches. Nearby contact and point matches are approximate angular distances within 0.08°. They describe proximity to source geometry.

## Source packs

| Pack | Scientific content |
| --- | --- |
| **Earth · EarthByte global plate model** | Pinned EarthByte 3.0 finite rotations and 411 topology slices in an optimized mantle reference frame. Boundaries and deformation networks retain their source identifiers and adjacency. [Prepare the pack and verify it](Plate-Reconstruction.md) |
| **Earth · GSC Open File 5529** | 17 layers at about 1:20 million to 1:35 million. Includes 13,920 worldwide bedrock-domain polygons, 1,099 primary fault features, age/rock, felsic, mafic and Precambrian maps, classified faults, coastlines and separate Antarctic polar layers. The bedrock records join the published unit names, ages, rock types, settings and reference IDs by `RUNO`. Fault attributes join by `FTNO`. |
| **Earth · Australia survey units** | Geoscience Australia’s 1:1 million national compilation. Contains 242,703 original unit records (242,702 with polygon geometry), 12,812 linear geological units and 6,310 framework polygons. The unit layers preserve the mapped name, stratigraphic ID, original fields and associated stratigraphy, lithology and geological event records. |
| **Earth · Australia survey structures** | 559,983 mapped contacts, 103,952 faults and shear-displacement features, and 17,854 supporting lines. Install alongside the units when you need contacts and structure. |
| **Earth · Ireland GSI** | 1:100,000 geology for the Republic of Ireland. Includes 25,958 named or classified bedrock polygons with joined GSI lexicon records, 20,231 geological lines, 203,643 mapped outcrop polygons and 16,252 structural observation points. |
| **Earth · United Kingdom BGS** | BGS Geology 625K at 1:625,000, for Great Britain and included Northern Ireland areas. Contains 11,244 bedrock polygons with original Lexicon unit names, ranks, parent formations and ages, plus dykes, faults and superficial deposits. |
| **Earth · Scotland, Buchan** | 91 monazite analyses at nine specimens, each with three apparent age systems available as selectable layers. Includes seven whole-rock XRF assays. [Prepare the pack](#buchan-metamorphic-specimens) |
| **Earth · Switzerland swisstopo** | Optional GeoMaps 500 pack with 23,216 surface-geology polygons and 12,739 tectonic discontinuities. It preserves publisher rock, tectonic and German age fields at 1:500,000. [Prepare the pack](#switzerland-national-geology) |
| **Earth · Türkiye, North Lake Van** | Optional regional observation pack with 45 WGS84 specimen locations and measured K–Ar groundmass ages. It retains the reported 2σ age uncertainties and original paper references. [Prepare the pack](#north-lake-van-dated-specimens) |
| **Earth · Hawaiʻi USGS** | The original statewide Open-File Report 2007–1089 GIS for the eight principal Hawaiian islands, mostly mapped at 1:100,000. It contains 9,862 unit polygons with named volcanic and sedimentary units, ages and source references, plus mapped faults, dykes and ash traces. |
| **Earth · Ontario Grenville** | 409 CGMC polygons from the 2011 Ontario Geological Survey map at 1:250,000, with 75,205 vertices, retained source identifiers and eight georeferenced Whetstone Lake whole-rock assay records. [Offline project](Projects.md) |
| **Earth · New Jersey shallow shelf** | Three Expedition 313 boreholes with 612 measured core runs and 87 interpreted boundary records. The six cited source tables are bundled. [Add and inspect boreholes](#subsurface-sections) |
| **Earth · NOAA ETOPO2v2c** | Global 10,800 × 5,400 numerical land elevation and seafloor depth at 2 arcminutes, in metres relative to the source sea-level reference. Underlying survey resolution varies, particularly in the Arctic. |
| **Moon · USGS Unified Geologic Map v2** | Seven layers from the 1:5 million GIS, including 12,247 source unit polygons, 32,625 geological contacts, 3,800 mapped linear features, unit-label points, map boundary and equatorial and polar masks. |
| **Moon · NASA LRO LOLA** | Global `LDEM_16`, at 16 pixels per degree (about 1.9 km at the equator), with heights in metres relative to the 1,737,400 m reference sphere. Original samples have a 0.5 m quantization. |
| **Mars · USGS SIM 3292** | Seven layers from the 1:20 million GIS, including 1,311 source unit polygons, 3,800 contact records (3,709 with line geometry), 3,593 mapped structures, unit labels, nine historical landing sites, contact-border records and 22 regional map footprints. Footprints identify source map extents. Unit descriptions are joined from the publication. |
| **Mars · NASA MGS MOLA** | Global `MEGT90N000EB`, at 16 pixels per degree (about 3.7 km at the equator), in metres relative to the Martian areoid. |
| **Moon · Apollo 15 Hadley–Apennine** | 176 USGS I-723 polygons at 1:50,000, a 5 m LROC height grid and two Station 9A assays. |
| **Mars · Gale and Bradbury** | Nine georeferenced contours from a published Gale geomorphic map, a native 1 m height window and three Curiosity APXS observations. |

On Earth, the global compilation includes some names alongside generalized rock domains. For survey-scale inspection, enable the regional bedrock layer for the area. Its footprint reflects its publisher's coverage and may end at a coastline or jurisdiction boundary. Coordinate lookup can return an empty set beyond that footprint. [Coverage goals](Coverage-Goals.md)

A regional north-up elevation grid can declare outer pixel edges as `bounds_east_degrees` in `[west, south, east, north]` order. The pack stores original cell ordering and missing values. Distances between pixels may vary with latitude as recorded by the source projection. The native display uses regional height where a cell has data and the active coarser coverage elsewhere. [Regional grid products, scales and limits](Planetary-Projects.md)

## Command line and MCP

```sh
palikoi atlas catalog
palikoi atlas sources
palikoi atlas verify /path/to/earth-switzerland-swisstopo-500k --preset earth-switzerland-swisstopo-500k
palikoi atlas verify /path/to/earth-global-geology-gsc
palikoi atlas inspect /path/to/earth-global-geology-gsc 37.748 14.999
palikoi atlas feature /path/to/earth-global-geology-gsc bedrock-domains 7880
palikoi atlas list
```

`verify` checks the manifest, reads every layer and reports provenance, feature counts and how many records carry geometry. `--preset` also checks the pack's ID and body against the chosen catalog entry. `atlas list` and MCP `list_atlas_packs` report declared layer metadata. Payloads load when queried, verified or pinned. Vector queries use a bounding-volume tree and preserve the original feature order. `inspect` returns the available source records for a latitude and east longitude in degrees. `feature` retrieves a record by layer and original feature ID, including source rows that carry attributes without geometry.

Set `PALIKOI_ATLAS_PACKS` to override the saved registration in the app, CLI or local MCP process. Use colons between paths on macOS and Linux and semicolons on Windows. An empty value selects zero packs. `list_atlas_catalog` describes the curated packages independently of what is installed. [MCP discovery and verification](Agent-Integration.md)

An Earth plate model pack has a dedicated manifest section for the reference frame, source inputs, pole rotations, routing intervals and topology slices. `verify` checks each topology slice. The native atlas opens slices as selected. `atlas reconstruct` accepts fractional ages for points and `atlas plate-topology` reads a whole-Ma slice. [Formats and model inputs](Plate-Reconstruction.md)

## Terrain sections

In the development build, choose **Data sources → Terrain section** and select an installed elevation grid. Enter geographic or planetocentric latitude and east-positive longitude for both endpoints. The section shows elevation in metres, the publisher's datum, and the count of samples with values, missing cells, and out-of-footprint locations. **Save CSV** exports the profile. The same command-line workflow is available offline.

```sh
palikoi atlas profile /path/to/moon-apollo15-hadley lroc-apollo15-dtm 26.13048 3.56367 26.13048 3.65000 161 apollo-15-profile.csv
```

Each `mantlume-terrain-profile-csv/1` row gives the source pack and layer, their manifest and layer SHA-256 digests, native scale, vertical datum, sample coordinates and distance in metres. Positions are equally spaced along the shorter great-circle arc, including both endpoints. Horizontal distances use a sphere with the NASA volumetric mean radius of the selected body. The altitude is the value of the containing native cell. `grid_row` increases southward and `grid_column` increases eastward, both from zero. An `observed` row has a value. A `no-data` row keeps the missing source cell's indices and leaves elevation empty. An `outside-grid` row leaves the indices and elevation empty. The section draws a gap for each missing run. [Planetary reference radii](https://nssdc.gsfc.nasa.gov/planetary/factsheet/) · [Regional terrain provenance](Planetary-Projects.md)

The Whetstone Lake burial history is a simulated parcel path. A geographic subsurface section there still needs independently located depth observations and geometry.

## Subsurface sections

The Expedition 313 thermal example pairs its borehole section with a separate IHFC heat-flow layer. The `--region m0027a` option prepares four New Jersey coast and shelf records from the SHA-256-verified workbook and independent text export. Extract the publisher's v2026.03 archive and use the existing GIS preparation environment and Paper workbook reader. The regional control uses the 50 mW/m² marine COST-B-2 observation. [Methods and offsets](Stratigraphy-and-Basins.md#expedition-313-worked-examples) · [IHFC publisher files](https://datapub.gfz-potsdam.de/download/10.5880.FIDGEO.2024.014-VEueRf/)

```sh
python3 -B tools/prepare_ihfc_control.py PALIKOI_PAPER IHFC.xlsx IHFC.txt NEW_OUTPUT --region m0027a
```

Add the bundled **United States · New Jersey shelf boreholes** in **Data sources → Browse atlas packs**. Then open **Data sources → Subsurface section**. The default section runs from M0027A to M0029A, 21.946 km along the shorter great-circle arc. M0028A projects 13.096 km along and 7.0 m to the right. Choose a borehole and enter a depth, or click a plotted column. The inspector exposes the original DOI, data row and publisher values. **Seismic boundary records** also lists qualified depths and ranges. **Show borehole on map** selects its original coordinate.

```sh
palikoi atlas install-iodp313 NEW_FOLDER
palikoi atlas subsurface NEW_FOLDER borehole-logs 39.634101 -73.621691 39.519508 -73.413208 1000
palikoi atlas subsurface NEW_FOLDER borehole-logs 39.634101 -73.621691 39.519508 -73.413208 1000 SECTION.csv
```

The section places in-range boreholes on the arc with a 6,371 km mean Earth radius. Positive cross-track distance is to the right from start to finish. The input offset is a nonnegative limit in metres. Depth increases below the local seafloor at each borehole. The source core tops use CSF-A. Run bottoms are top plus reported drilled length, rounded to centimetres. Recovery is the publisher's percentage for the complete run. A partially recovered run supplies the amount recovered. Its vertical distribution inside the run is unknown. Overlapping runs, zero recovery, recovery over 100%, and gaps are preserved.

The boundary track marks 53 single numeric entries from the publisher’s actual-depth column. The report preserves all 87 interpretations, including blank entries, alternatives, depth ranges and original qualifiers. Boundary picks remain isolated at each borehole. JSON returns both complete source tables for each hole with column names and metadata. The CSV has 699 rows with signed distances in metres, separate record kinds, source row numbers, original values and SHA-256 digests. Spot depths and qualifications are supplied by the Expedition 313 Scientists. [PANGAEA archive](https://iodp.pangaea.de/front_content.php?idcat=313) · [Core M0027A](https://doi.org/10.1594/PANGAEA.753971) · [Core M0028A](https://doi.org/10.1594/PANGAEA.753972) · [Core M0029A](https://doi.org/10.1594/PANGAEA.753973) · [Boundary M0027A](https://doi.org/10.1594/PANGAEA.761245) · [Boundary M0028A](https://doi.org/10.1594/PANGAEA.757360) · [Boundary M0029A](https://doi.org/10.1594/PANGAEA.761248)

The M0027A scenarios use an explicit geological interpretation of the section and the published composite-depth chronology. Both scenarios retain the assumptions that make the column usable for inference or backstripping. [Expedition 313 worked examples](Stratigraphy-and-Basins.md#expedition-313-worked-examples)

Imported BGS borehole index points are also selectable in **Subsurface section**. The section uses the same horizontal projection and plots each positive published length from its borehole start. The index leaves collar elevation and inclination unspecified. The index retains any depth code, source precision, scan URL and AGS URL. In JSON it is a `publisher_borehole_index` column with an `index_record`. Its CSV row uses `bottom_m` for the reported length and leaves that cell empty when the length is unavailable. Open the linked scan to inspect its log and datum. [BGS index](https://www.bgs.ac.uk/datasets/boreholes-index/) · [BGS index codes](https://mapapps2.bgs.ac.uk/geoindex_layer_help/Borehole_scans.htm)

## Format and preparation

A version-one manifest records the body, pack version, geographic east-positive coordinates and per-layer identity, provenance, coverage, license and scale. It stores native coordinate-system definitions with each reprojected layer. Vector files use little-endian double-precision angular positions, grouped parts, source feature IDs and JSON attribute records. Global numerical grids preserve signed samples, declared datums, units and sampling intervals. Queries return the source cell that contains the coordinate. Global NASA grids were shifted to the pack's west-to-east longitude order.

Content-pinned projects record the SHA-256 of the exact manifest bytes and every declared layer file. Moving the extracted folder preserves its identity and digests. Publish a new pack version when its distributed contents change. [Project editions and migration](Projects.md#reopen-and-verify)

Imported disciplinary layers can declare `publisher_response` with the adjacent original `publisher-response.json` or `publisher-response.csv`, its SHA-256, and the request or file URL. Pack opening checks the original's digest. JSON field names and geometry IDs stay linked to their provider records. The same feature can be reopened by numeric ID through the CLI and MCP.

The release tool consumes original publisher files using GIS libraries during preparation. The Rust app reads the prepared packs directly. The recipes identify the precise inputs and table joins. In the Mars world map, 601 unit vertices slightly beyond the inverse Robinson projection's outer boundary were corrected to the rim. The largest adjustment was about 1.84 km in the source projection. Use the original GIS for work in that projection. [Preparation tool](https://github.com/bnelabs/palikoi/blob/main/tools/prepare_atlas.py) · [Source recipes](https://github.com/bnelabs/palikoi/tree/main/tools/recipes)

The earlier global release verified 42 layers at 17 geological controls and checked 10 terrain locations. The additional 12 survey layers have matching publisher feature counts. Exact lookups matched the three regional archives at 13 controls, and offshore queries preserved missing geology. [Global release and verification](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.1) · [Regional release and verification](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.2)

### Sources

- Earth uses the current Natural Resources Canada distribution of Chorlton, L.B. (2007), *Generalized geology of the world*, Open File 5529. The publishing repository identifies the Open Government Licence – Canada. The archived CD text remains in the source material. [Source record](https://doi.org/10.4095/223767) · [Current rights metadata](https://ostr-backend-prod.azure.cloud.nrcan-rncan.gc.ca/server/api/core/items/9b769ab3-5525-4f3f-984d-493dafbcbf0d) · [Licence](https://open.canada.ca/en/open-government-licence-canada/)
- The Australian layers adapt Raymond, O.L., Liu, S., Gallagher, R., Zhang, W. and Highet, L.M. (2012), *Surface Geology of Australia, 1:1 million scale, 2012 edition*, © Commonwealth of Australia (Geoscience Australia). The packs reproject and repackage the source with a Palikoi display palette. [Original data](https://doi.org/10.26186/74619) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
- The Ireland pack contains Irish Public Sector Data (Geological Survey Ireland) licensed under a Creative Commons Attribution 4.0 International (CC BY 4.0) licence. [Original GIS and licence](https://data.gov.ie/dataset/bedrock-geology-1100000-ireland-roi-itm)
- The United Kingdom pack contains British Geological Survey materials © UKRI from the BGS Geology 625K Shapefile distribution, adapted under the Open Government Licence. [Original GIS and terms](https://www.bgs.ac.uk/datasets/bgs-geology-625k/)
- The Hawaiʻi pack uses Sherrod, D.R., Sinton, J.M., Watkins, S.E. and Brunt, K.M. (2007), *Geologic Map of the State of Hawaiʻi*, USGS Open-File Report 2007–1089. The later SIM 3143 edition remains a coverage upgrade. [Original GIS](https://pubs.usgs.gov/of/2007/1089/) · [Later publication](https://pubs.usgs.gov/publication/sim3143)
- Ontario Grenville adapts Lawley et al. (2024), *Canada geological map compilation*, Geological Survey of Canada Open File 9169, selecting 2011 OGS features. © His Majesty the King in Right of Canada, as represented by the Minister of Natural Resources, 2024. This adaptation uses the Open File's non-commercial terms. NRCan did not produce or endorse the work. [Original data and terms](https://doi.org/10.4095/pf995j5tgu)
- Earth elevations adapt NOAA NGDC (2006), *2-minute Gridded Global Relief Data (ETOPO2) v2* in its cell-centered edition. [NOAA data and provenance](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2/ETOPO2v2-2006/ETOPO2v2c/ETOPO2v2c_ReadMe.txt)
- The Moon uses the USGS Astrogeology release of Fortezzo, Spudis and Harrel (2020), *Unified Geologic Map of the Moon* v2. [Original archive](https://astrogeology.usgs.gov/search/map/Moon/Geology/Unified_Geologic_Map_of_the_Moon_GIS_v2/)
- Mars uses Tanaka et al. (2014), *Geologic Map of Mars*, USGS Scientific Investigations Map 3292. [Original GIS](https://pubs.usgs.gov/sim/3292/) · [Citation](https://doi.org/10.3133/sim3292)
- The planetary elevation products come from the NASA Planetary Data System and the science teams for the Lunar Reconnaissance Orbiter and Mars Global Surveyor. [LRO LOLA archive](https://pds-geosciences.wustl.edu/missions/lro/lola.htm) · [MGS MOLA gridded data](https://doi.org/10.17189/1519460)

### Switzerland national geology

GeoMaps 500 adapts the German vector edition of the *Geological Map of Switzerland 1:500,000* (2005, archive `GK500-V-4.zip`). The survey polygons include areas just beyond the national boundary, including surrounding lake and cross-border coverage where the publisher mapped it. Palikoi retains the source feature IDs, unit labels, lithology, the `PERIODE`, `EPOCHE` and `STUFE` labels, certainty on mapped discontinuities, and original attributes. It transforms LV95 (`EPSG:2056`) horizontal coordinates to east-positive geographic degrees. ©swisstopo. [Publisher product](https://www.swisstopo.admin.ch/en/geomaps-500-vector) · [Original vector archive](https://cms.geo.admin.ch/ogd/geology/gk500-vector/products/GK500-V-4.zip) · [Open Government Data terms](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices)

Verify the upstream ZIP SHA-256 `d38de25a79606441c8550538ecdef0f48aa4fe43f43bd74764851e8739b6e075`. Extract it and run the existing GIS preparation tool. Use the extracted output through the Switzerland entry in the source catalog.

```sh
python3 tools/prepare_atlas.py /path/to/extracted-source /tmp/earth-switzerland-swisstopo-500k tools/recipes/switzerland-500k.json
palikoi atlas inspect /tmp/earth-switzerland-swisstopo-500k 46.9480 7.4474
```

### Buchan metamorphic specimens

The Buchan pack joins published specimen IDs from Table S1 to the XRF measurements in Table S3 and the monazite analyses in Table S13. It offers separate layers for ²⁰⁶Pb/²³⁸U, ²⁰⁷Pb/²³⁵U and ²⁰⁷Pb/²⁰⁶Pb dates. The latter two are opt-in. Each retains all reported ratios and 2σ errors, discordance, grain ID, source worksheet row, and specimen and mineral context. The timescale shows a grain's apparent date. Interpret regional ages using the authors' concordia regressions. [Article](https://doi.org/10.1144/jgs2021-040) · [Versioned CC BY 4.0 supplement](https://doi.org/10.6084/m9.figshare.16515396.v1)

Retrieve the published spreadsheet and the British National Grid transformation grid. The preparation tool verifies both SHA-256 digests and uses the existing GIS preparation environment plus openpyxl. The recorded ETRS89 positions use the centers of the reported 100 m source grid cells. After building, open the extracted folder under **Data sources → Browse atlas packs → Scotland · Buchan metamorphic specimens**. [Spreadsheet download](https://ndownloader.figshare.com/files/30547827) · [OSTN15 grid](https://cdn.proj.org/uk_os_OSTN15_NTv2_OSGBtoETRS.tif) · [Field validation](Buchan-Transect.md)

```sh
python3 -B tools/prepare_buchan_atlas.py TABLES.xlsx uk_os_OSTN15_NTv2_OSGBtoETRS.tif /tmp/earth-uk-buchan-observations
palikoi atlas verify /tmp/earth-uk-buchan-observations --preset earth-uk-buchan-observations
palikoi atlas feature /tmp/earth-uk-buchan-observations whole-rock 23
```

### North Lake Van dated specimens

The local preparation recipe extracts the numerical observations from the corrected 2010 publication by Lebedev, Sharkov, Keskin and Oyan. Its table on pages 1550–1551 provides reported WGS84 locations, sample IDs, ages and 2σ uncertainty for 45 specimens with ages from 0.29 to 14.9 Ma. The pack includes the published potassium and radiogenic argon amounts with their 1σ uncertainties. The paper reports the reference frame and leaves positional accuracy unspecified. The article and figures remain under their publishers' and authors' rights. [Original study](https://doi.org/10.1134/S1028334X1008009X) · [Corrected publisher PDF](https://link.springer.com/content/pdf/10.1134%2FS1028334X10110309.pdf)

Prepare the pack locally with PyMuPDF and the GIS preparation environment. The extractor checks the corrected publisher PDF's SHA-256 before reading. In Palikoi, choose **Data sources → Browse atlas packs → Türkiye · North Lake Van** and open the prepared folder. Select a map point or use **Dated specimens** to find a record by age. The inspector supplies the source measurement and **Offline source records** opens the full attributed record. [Timeline and uncertainty](Geological-Timescale.md#compare-a-measured-age-with-the-chart)

```sh
mkdir -p /tmp/palikoi-lake-van-source
python3 tools/prepare_lake_van_ages.py /path/to/corrected.pdf /tmp/palikoi-lake-van-source/lake-van-ages.geojson
python3 tools/prepare_atlas.py /tmp/palikoi-lake-van-source /tmp/earth-turkiye-lake-van-ages tools/recipes/turkiye-lake-van-ages.json
palikoi atlas verify /tmp/earth-turkiye-lake-van-ages --preset earth-turkiye-lake-van-ages
palikoi atlas feature /tmp/earth-turkiye-lake-van-ages volcanic-groundmass-ages 8112
```

For additional Earth sources, an optional `mantlume-geochronology/1` point layer uses one point per feature and supplies `sample_id`, `method`, and `material` text plus numeric `age_ma` and `uncertainty_2sigma_ma` in the original attributes. Preserve other reported analytical fields and the source at their published precision.

To prepare your own data source, use a recipe with the layer geometry kind, input path and publisher metadata. `prepare_atlas.py` reads sources supported by Fiona and transforms them using the input CRS. Fill in the source, license, coverage and native scale from the publisher. Test the resulting pack with `palikoi atlas verify` and verify a known coordinate before adding it to the app.
