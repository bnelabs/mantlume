# Offline atlas packs

Download the application and the packs for the areas you work on. The app and each data archive are versioned independently. Keep the extracted folders anywhere readable by the application. [Current app and Ontario pack](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0) · [Additional Earth survey packs](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.2) · [Global and planetary packs](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.1)

1. Extract each `.tar.gz` archive. Keep `manifest.json` and its layers together. The two optional Australian packs expand to about 2.5 GiB together.
2. Open TelluDeck, choose **Import**, and select the extracted pack directory or its manifest.
3. Choose **Offline layers** to enable geological units, contacts, faults or other overlays. The map shows the active source layers as you zoom. Click a coordinate and open **Offline source records** to see the original attributes and their source metadata.
4. Reopen TelluDeck with the packs in the same folders. The app saves their locations in a small settings file. An imported pack opens entirely from local files.

The interface uses display colors chosen by TelluDeck. At world zoom it simplifies the drawing to keep navigation responsive. The inspector uses the retained source-resolution geometry, including polygon holes and multipart features. Where several mapped units overlap, the detailed record retains the matches. Nearby contact and point matches are approximate angular distances within 0.08°. They describe proximity to source geometry.

## Source packs

| Pack | Scientific content |
| --- | --- |
| **Earth · GSC Open File 5529** | 17 layers at about 1:20 million to 1:35 million. Includes 13,920 worldwide bedrock-domain polygons, 1,099 primary fault features, age/rock, felsic, mafic and Precambrian maps, classified faults, coastlines and separate Antarctic polar layers. The bedrock records join the published unit names, ages, rock types, settings and reference IDs by `RUNO`. Fault attributes join by `FTNO`. |
| **Earth · Australia survey units** | Geoscience Australia’s 1:1 million national compilation. Contains 242,703 original unit records (242,702 with polygon geometry), 12,812 linear geological units and 6,310 framework polygons. The unit layers preserve the mapped name, stratigraphic ID, original fields and associated stratigraphy, lithology and geological event records. |
| **Earth · Australia survey structures** | 559,983 mapped contacts, 103,952 faults and shear-displacement features, and 17,854 supporting lines. Install alongside the units when you need contacts and structure. |
| **Earth · Ireland GSI** | 1:100,000 geology for the Republic of Ireland. Includes 25,958 named or classified bedrock polygons with joined GSI lexicon records, 20,231 geological lines, 203,643 mapped outcrop polygons and 16,252 structural observation points. |
| **Earth · United Kingdom BGS** | BGS Geology 625K at 1:625,000, for Great Britain and included Northern Ireland areas. Contains 11,244 bedrock polygons with original Lexicon unit names, ranks, parent formations and ages, plus dykes, faults and superficial deposits. |
| **Earth · Hawaiʻi USGS** | The original statewide Open-File Report 2007–1089 GIS for the eight principal Hawaiian islands, mostly mapped at 1:100,000. It contains 9,862 unit polygons with named volcanic and sedimentary units, ages and source references, plus mapped faults, dykes and ash traces. |
| **Earth · Ontario Grenville** | 409 CGMC polygons from the 2011 Ontario Geological Survey map at 1:250,000, with 75,205 vertices, retained source identifiers and eight georeferenced Whetstone Lake whole-rock assay records. [Offline project](Projects.md) |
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
telludeck atlas verify /path/to/earth-global-geology-gsc
telludeck atlas inspect /path/to/earth-global-geology-gsc 37.748 14.999
telludeck atlas feature /path/to/earth-global-geology-gsc bedrock-domains 7880
telludeck atlas list
```

`verify` checks the manifest, reads every layer and reports provenance, feature counts and how many records carry geometry. `inspect` returns the available source records for a latitude and east longitude in degrees. `feature` retrieves a record by layer and original feature ID, including source rows that carry attributes without geometry. Use `MANTLUME_ATLAS_PACKS` with a colon-separated set of pack paths to override the saved atlas configuration in both the app and local MCP server. The server's `list_atlas_packs` and `inspect_atlas_packs` tools read those registered files.

## Format and preparation

A version-one manifest records the body, pack version, geographic east-positive coordinates and per-layer identity, provenance, coverage, license and scale. It stores native coordinate-system definitions with each reprojected layer. Vector files use little-endian double-precision angular positions, grouped parts, source feature IDs and JSON attribute records. Global numerical grids preserve signed samples, declared datums, units and sampling intervals. Queries return the source cell that contains the coordinate. Global NASA grids were shifted to the pack's west-to-east longitude order.

The release tool consumes original publisher files using GIS libraries during preparation. The Rust app reads the prepared packs directly. The recipes identify the precise inputs and table joins. In the Mars world map, 601 unit vertices slightly beyond the inverse Robinson projection's outer boundary were corrected to the rim. The largest adjustment was about 1.84 km in the source projection. Use the original GIS for work in that projection. [Preparation tool](https://github.com/bnelabs/mantlume/blob/main/tools/prepare_atlas.py) · [Source recipes](https://github.com/bnelabs/mantlume/tree/main/tools/recipes)

The earlier global release verified 42 layers at 17 geological controls and checked 10 terrain locations. The additional 12 survey layers have matching publisher feature counts. Exact lookups matched the three regional archives at 13 controls, and offshore queries preserved missing geology. [Global release and verification](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.1) · [Regional release and verification](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.2)

### Sources

- Earth uses the current Natural Resources Canada distribution of Chorlton, L.B. (2007), *Generalized geology of the world*, Open File 5529. The publishing repository identifies the Open Government Licence – Canada. The archived CD text remains in the source material. [Source record](https://doi.org/10.4095/223767) · [Current rights metadata](https://ostr-backend-prod.azure.cloud.nrcan-rncan.gc.ca/server/api/core/items/9b769ab3-5525-4f3f-984d-493dafbcbf0d) · [Licence](https://open.canada.ca/en/open-government-licence-canada/)
- The Australian layers adapt Raymond, O.L., Liu, S., Gallagher, R., Zhang, W. and Highet, L.M. (2012), *Surface Geology of Australia, 1:1 million scale, 2012 edition*, © Commonwealth of Australia (Geoscience Australia). The packs reproject and repackage the source with a TelluDeck display palette. [Original data](https://doi.org/10.26186/74619) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
- The Ireland pack contains Irish Public Sector Data (Geological Survey Ireland) licensed under a Creative Commons Attribution 4.0 International (CC BY 4.0) licence. [Original GIS and licence](https://data.gov.ie/dataset/bedrock-geology-1100000-ireland-roi-itm)
- The United Kingdom pack contains British Geological Survey materials © UKRI from the BGS Geology 625K Shapefile distribution, adapted under the Open Government Licence. [Original GIS and terms](https://www.bgs.ac.uk/datasets/bgs-geology-625k/)
- The Hawaiʻi pack uses Sherrod, D.R., Sinton, J.M., Watkins, S.E. and Brunt, K.M. (2007), *Geologic Map of the State of Hawaiʻi*, USGS Open-File Report 2007–1089. The later SIM 3143 edition remains a coverage upgrade. [Original GIS](https://pubs.usgs.gov/of/2007/1089/) · [Later publication](https://pubs.usgs.gov/publication/sim3143)
- Ontario Grenville adapts Lawley et al. (2024), *Canada geological map compilation*, Geological Survey of Canada Open File 9169, selecting 2011 OGS features. © His Majesty the King in Right of Canada, as represented by the Minister of Natural Resources, 2024. This adaptation uses the Open File's non-commercial terms. NRCan did not produce or endorse the work. [Original data and terms](https://doi.org/10.4095/pf995j5tgu)
- Earth elevations adapt NOAA NGDC (2006), *2-minute Gridded Global Relief Data (ETOPO2) v2* in its cell-centered edition. [NOAA data and provenance](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2/ETOPO2v2-2006/ETOPO2v2c/ETOPO2v2c_ReadMe.txt)
- The Moon uses the USGS Astrogeology release of Fortezzo, Spudis and Harrel (2020), *Unified Geologic Map of the Moon* v2. [Original archive](https://astrogeology.usgs.gov/search/map/Moon/Geology/Unified_Geologic_Map_of_the_Moon_GIS_v2/)
- Mars uses Tanaka et al. (2014), *Geologic Map of Mars*, USGS Scientific Investigations Map 3292. [Original GIS](https://pubs.usgs.gov/sim/3292/) · [Citation](https://doi.org/10.3133/sim3292)
- The planetary elevation products come from the NASA Planetary Data System and the science teams for the Lunar Reconnaissance Orbiter and Mars Global Surveyor. [LRO LOLA archive](https://pds-geosciences.wustl.edu/missions/lro/lola.htm) · [MGS MOLA gridded data](https://doi.org/10.17189/1519460)
