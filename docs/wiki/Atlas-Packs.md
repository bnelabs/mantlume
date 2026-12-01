# Offline atlas packs

Download the application and the packs for the bodies you work on. The app and each data archive are versioned independently. Keep the extracted folders anywhere readable by the application. [Atlas pack release](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.1)

1. Extract each `.tar.gz` archive. Keep `manifest.json` and its layers together. The two optional Australian packs expand to about 2.5 GiB together.
2. Open Mantlume, choose **Import**, and select the extracted pack directory or its manifest.
3. Choose **Offline layers** to enable geological units, contacts, faults or other overlays. The map shows the active source layers as you zoom. Click a coordinate and open **Offline source records** to see the original attributes and their source metadata.
4. Reopen Mantlume with the packs in the same folders. The app saves their locations in a small settings file. An imported pack opens entirely from local files.

The interface uses display colors chosen by Mantlume. At world zoom it simplifies the drawing to keep navigation responsive. The inspector uses the retained source-resolution geometry, including polygon holes and multipart features. Where several mapped units overlap, the detailed record retains the matches. Nearby contact and point matches are approximate angular distances within 0.08°. They describe proximity to source geometry.

## Source packs

| Pack | Scientific content |
| --- | --- |
| **Earth · GSC Open File 5529** | 17 layers at about 1:20 million to 1:35 million. Includes 13,920 worldwide bedrock-domain polygons, 1,099 primary fault features, age/rock, felsic, mafic and Precambrian maps, classified faults, coastlines and separate Antarctic polar layers. The bedrock records join the published unit names, ages, rock types, settings and reference IDs by `RUNO`. Fault attributes join by `FTNO`. |
| **Earth · Australia survey units** | Geoscience Australia’s 1:1 million national compilation. Contains 242,703 original unit records (242,702 with polygon geometry), 12,812 linear geological units and 6,310 framework polygons. The unit layers preserve the mapped name, stratigraphic ID, original fields and associated stratigraphy, lithology and geological event records. |
| **Earth · Australia survey structures** | 559,983 mapped contacts, 103,952 faults and shear-displacement features, and 17,854 supporting lines. Install alongside the units when you need contacts and structure. |
| **Earth · NOAA ETOPO2v2c** | Global 10,800 × 5,400 numerical land elevation and seafloor depth at 2 arcminutes, in metres relative to the source sea-level reference. Underlying survey resolution varies, particularly in the Arctic. |
| **Moon · USGS Unified Geologic Map v2** | Seven layers from the 1:5 million GIS, including 12,247 source unit polygons, 32,625 geological contacts, 3,800 mapped linear features, unit-label points, map boundary and equatorial and polar masks. |
| **Moon · NASA LRO LOLA** | Global `LDEM_16`, at 16 pixels per degree (about 1.9 km at the equator), with heights in metres relative to the 1,737,400 m reference sphere. Original samples have a 0.5 m quantization. |
| **Mars · USGS SIM 3292** | Seven layers from the 1:20 million GIS, including 1,311 source unit polygons, 3,800 contact records (3,709 with line geometry), 3,593 mapped structures, unit labels, nine historical landing sites, contact-border records and 22 regional map footprints. Footprints identify source map extents. Unit descriptions are joined from the publication. |
| **Mars · NASA MGS MOLA** | Global `MEGT90N000EB`, at 16 pixels per degree (about 3.7 km at the equator), in metres relative to the Martian areoid. |

On Earth, the global compilation includes some names alongside generalized rock domains. The Australian national survey provides finer named units across its footprint. Detail elsewhere follows the available local source maps. Coordinate lookup can return an empty set where the source has no mapped polygon. [Coverage goals](Coverage-Goals.md)

## Command line and MCP

```sh
mantlume atlas verify /path/to/earth-global-geology-gsc
mantlume atlas inspect /path/to/earth-global-geology-gsc 37.748 14.999
mantlume atlas feature /path/to/earth-global-geology-gsc bedrock-domains 7880
mantlume atlas list
```

`verify` checks the manifest, reads every layer and reports provenance, feature counts and how many records carry geometry. `inspect` returns the available source records for a latitude and east longitude in degrees. `feature` retrieves a record by layer and original feature ID, including source rows that carry attributes without geometry. Use `MANTLUME_ATLAS_PACKS` with a colon-separated set of pack paths to override the saved atlas configuration in both the app and local MCP server. The server's `list_atlas_packs` and `inspect_atlas_packs` tools read those registered files.

## Format and preparation

A version-one manifest records the body, pack version, geographic east-positive coordinates and per-layer identity, provenance, coverage, license and scale. It stores native coordinate-system definitions with each reprojected layer. Vector files use little-endian double-precision angular positions, grouped parts, source feature IDs and JSON attribute records. Global numerical grids preserve signed samples, declared datums, units and sampling intervals. Queries return the source cell that contains the coordinate. Global NASA grids were shifted to the pack's west-to-east longitude order.

The release tool consumes original publisher files using GIS libraries during preparation. The Rust app reads the prepared packs directly. The recipes identify the precise inputs and table joins. In the Mars world map, 601 unit vertices slightly beyond the inverse Robinson projection's outer boundary were corrected to the rim. The largest adjustment was about 1.84 km in the source projection. Use the original GIS for work in that projection. [Preparation tool](https://github.com/bnelabs/mantlume/blob/main/tools/prepare_atlas.py) · [Source recipes](https://github.com/bnelabs/mantlume/tree/main/tools/recipes)

All 42 layers passed the pack reader. Exact lookups matched the original GIS at 17 geological control locations, including all seven Earth continents, Uluru, Apollo 17 and Jezero. Another 10 control points matched the original NOAA and NASA terrain cells. The archive checksums accompany the app and pack downloads. [Release and verification](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.1)

### Sources

- Earth uses the current Natural Resources Canada distribution of Chorlton, L.B. (2007), *Generalized geology of the world*, Open File 5529. The publishing repository identifies the Open Government Licence – Canada. The archived CD text remains in the source material. [Source record](https://doi.org/10.4095/223767) · [Current rights metadata](https://ostr-backend-prod.azure.cloud.nrcan-rncan.gc.ca/server/api/core/items/9b769ab3-5525-4f3f-984d-493dafbcbf0d) · [Licence](https://open.canada.ca/en/open-government-licence-canada/)
- The Australian layers adapt Raymond, O.L., Liu, S., Gallagher, R., Zhang, W. and Highet, L.M. (2012), *Surface Geology of Australia, 1:1 million scale, 2012 edition*, © Commonwealth of Australia (Geoscience Australia). The packs reproject and repackage the source with a Mantlume display palette. [Original data](https://doi.org/10.26186/74619) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
- Earth elevations adapt NOAA NGDC (2006), *2-minute Gridded Global Relief Data (ETOPO2) v2* in its cell-centered edition. [NOAA data and provenance](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2/ETOPO2v2-2006/ETOPO2v2c/ETOPO2v2c_ReadMe.txt)
- The Moon uses the USGS Astrogeology release of Fortezzo, Spudis and Harrel (2020), *Unified Geologic Map of the Moon* v2. [Original archive](https://astrogeology.usgs.gov/search/map/Moon/Geology/Unified_Geologic_Map_of_the_Moon_GIS_v2/)
- Mars uses Tanaka et al. (2014), *Geologic Map of Mars*, USGS Scientific Investigations Map 3292. [Original GIS](https://pubs.usgs.gov/sim/3292/) · [Citation](https://doi.org/10.3133/sim3292)
- The planetary elevation products come from the NASA Planetary Data System and the science teams for the Lunar Reconnaissance Orbiter and Mars Global Surveyor. [LRO LOLA archive](https://pds-geosciences.wustl.edu/missions/lro/lola.htm) · [MGS MOLA gridded data](https://doi.org/10.17189/1519460)
