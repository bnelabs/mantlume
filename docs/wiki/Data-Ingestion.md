# Ingest local geoscience data

Use a mapping recipe to turn a source table into a verified offline pack. The original file stays in the pack as `source.bin`. A SHA-256 inventory pins the raw file, the exact JSON recipe and the normalized table. Verification reruns the mapping and compares the result byte for byte.

```sh
palikoi ingest sniff assays.csv > sniff.json
jq .recipe sniff.json > mapping.json
palikoi ingest preview assays.csv mapping.json
palikoi ingest map assays.csv mapping.json assay-pack
palikoi ingest verify assay-pack
palikoi qa check assay-pack --out quality.json --plots diagnostics
```

The sniffer proposes a delimiter, text encoding, decimal convention, column names and units. It recognizes UTF-8 with or without a BOM, UTF-16 LE/BE, Latin-1 and Windows-1252. Supported separators include comma, semicolon, tab, pipe and runs of whitespace in fixed-width exports. Review the inferred rows before using the recipe. A decimal mark followed by exactly three digits can be ambiguous.

A `palikoi-ingest-mapping/1` recipe uses one-based row and column indices. Set `header_row`, optional `units_row` and `first_data_row`. Set the inclusive `last_data_row` when footnotes have no recognizable heading. Add any known `source`, `citation`, `license`, `method` and `crs` values. If the sample region is known, give `region_bounds` as west, south, east and north in degrees. Each column can override its key, role, analyte, source unit, decimal convention and uncertainty basis.

The normalized table preserves preambles, footers, logical source row numbers, raw field strings and original units. Invalid and ragged records stay visible. Measured numeric values have a canonical unit when the recipe supplies a supported source unit. Conversions include age to Ma, pressure to GPa, temperature to °C, lengths to metres, heat flow to W/m², trace masses to ppm and aqueous concentrations within their reported measurement basis.

Tokens such as `<0.02`, `BDL`, `ND` and `tr` become explicitly censored cells. A reported bound is retained in both its source and canonical units. A missing bound is recorded as null. `NA`, blank fields and dashes retain a separate missing status. A value such as `12.4 ± 0.3` retains the magnitude, uncertainty, units and basis. The basis is unreported when the source and recipe omit it. Geographic WKT fields accept point, line and polygon geometries and their multipart versions in east-positive degrees. Keep the source CRS in the mapping.

## Coordinates and atlas packs

```sh
palikoi ingest coordinates location.json
palikoi ingest geojson observation.geojson survey-pack
palikoi ingest gml survey.gml survey-pack
palikoi ingest gpx traverse.gpx traverse-pack
palikoi ingest kml stations.kml station-pack
palikoi ingest las well.las well-pack
palikoi atlas verify well-pack
```

Set `system` to `geographic` for decimal degrees, degrees and decimal minutes, or degrees, minutes and seconds. `utm` accepts metre coordinates, an explicit zone and hemisphere, and `WGS84` or `NAD83`. It returns geographic degrees on the same datum. `osgb36` uses the Airy inverse projection and the Ordnance Survey seven-parameter Helmert transform by default. Its national datum approximation is about 3 m. For sub-metre horizontal work add `"ostn15": {"path": "/path/to/OSTN15_OSGM15_DataFile.txt", "sha256": "<file SHA-256>"}`. Palikoi checks the complete 1 km publisher grid and inverts its bilinearly interpolated horizontal shifts. The result reports ETRS89 latitude and longitude and the grid digest. The Ordnance Survey developer pack includes 40 independent horizontal control points. [NOAA transverse Mercator manual](https://www.ngs.noaa.gov/library/pdfs/NOAA_Manual_NOS_NGS_0005.pdf) · [Ordnance Survey developer resources](https://www.ordnancesurvey.co.uk/geodesy-positioning/coordinate-transformations/resources)

GeoJSON FeatureCollections retain properties, identifiers and original coordinates in the pinned source. Atlas layers use two-dimensional geometry. KML placemarks and GPX waypoints, routes and tracks keep their original source bytes. LAS supports a single numeric log in LAS 2.0 or 3.0 with wrapped or unwrapped records and a declared null sentinel. Locate a log when the file provides both collar coordinates. The record reports the original measured-depth basis. It leaves missing log samples explicitly null. [RFC 7946](https://www.rfc-editor.org/rfc/rfc7946) · [OGC KML](https://www.ogc.org/standards/kml/) · [GPX schema](https://www.topografix.com/GPX/1/1/) · [CWLS LAS 2.0](https://www.cwls.org/wp-content/uploads/2017/02/Las2_Update_Jan2017.pdf)

## Explicit online capture on macOS

```sh
palikoi ingest fetch 'HTTPS_URL' response-pack
palikoi ingest verify response-pack
palikoi ingest sniff response-pack
palikoi ingest map response-pack mapping.json offline-data
```

Supply the publisher's complete data URL, including query parameters needed by OGC services or ERDDAP. The response archive records the requested and final URL, status, Foundation response headers and the SHA-256 of the saved body. Map CSV, TSV and ERDDAP JSON tables directly from the response pack to carry that metadata forward. The ERDDAP JSON adapter pins its table projection and preserves the original response, column units, typed strings and null cells. [NOAA ERDDAP table formats](https://coastwatch.pfeg.noaa.gov/erddap/tabledap/documentation.html)

Use `palikoi ingest geojson response-pack survey-pack` for OGC API Features and GeoJSON responses from WFS or WMS GetFeatureInfo. The `gml` subcommand reads simple geographic WFS features with an explicit or inherited CRS84 or EPSG:4326 URI. It applies the declared axis order and keeps the original XML. For a WCS `GetCoverage` response request one north-up numeric GeoTIFF band in EPSG:4326. Pass the response archive to the optional coverage adapter below. [OGC WFS 2.0](https://docs.ogc.org/is/09-025r2/09-025r2.html) · [OGC WMS FeatureInfo](https://docs.ogc.org/per/16-035.html) · [EMODnet WCS examples](https://emodnet.ec.europa.eu/en/emodnet-web-service-documentation)

The offline CLI and MCP paths work with local files. On macOS, online capture uses Foundation. The root crate has zero library dependencies. Each source capture is capped at 16 MiB. Tables accept up to 256 columns and 500,000 fields. Atlas record and layer limits apply to spatial imports.

The MCP tools `sniff_data_file`, `preview_ingest_mapping`, `convert_coordinates`, and `verify_ingest_pack` are read-only. `create_ingest_pack` takes an explicit destination and creates a new directory. [Agent integration](Agent-Integration.md) · [Quality screening](Data-Quality.md)

## Optional file and database extraction

Build the separate companion with `cargo build --manifest-path tools/palikoi-ingest/Cargo.toml --locked --offline` and a temporary Cargo target directory. It emits `palikoi-external-data-extract/1` JSON with input and output digests.

```sh
palikoi-ingest xlsx lab.xlsx 1 120 "Major oxides" "Trace elements"
palikoi-ingest sqlite samples.sqlite assays 500
palikoi-ingest geopackage regional.gpkg outcrops 500
palikoi-ingest shapefile regional.shp regional.dbf regional.prj
palikoi-ingest netcdf transect.nc temperature 10000
palikoi-ingest coverage response-pack bathymetry-pack m "Lowest Astronomical Tide" surface-elevation
palikoi-ingest postgresql assays-select.json
```

- Excel extraction preserves sheets, original cell addresses, merge ranges, cached values and formulas. Read merged values from their recorded origin cells.
- SQLite and GeoPackage read a bounded physical table from an immutable in-memory copy of a complete rollback-journal snapshot. GeoPackage receipts preserve CRS metadata and original geometry bytes. [SQLite snapshot format](https://sqlite.org/c3ref/deserialize.html) · [GeoPackage 1.4](https://www.geopackage.org/spec140/)
- The Shapefile reader pairs geometry and attributes by record number. It retains the projection WKT, raw dBASE values and source component hashes. Its geometries use XY in the source CRS. [ESRI Shapefile specification](https://support.esri.com/en-us/technical-paper/esri-shapefile-technical-description-254)
- Classic CDF-1 and CDF-2 NetCDF extraction preserves variable dimensions, scalar type, attributes and raw data. Check the recorded scale, offset and fill-value conventions before interpreting the values. [NetCDF file formats](https://docs.unidata.ucar.edu/nug/current/file_format_specifications.html)
- The coverage adapter preserves the original TIFF, its HTTP metadata, the declared pixel registration and the raw numeric sample precision. A tagged NoData value becomes a missing cell. Use `palikoi ingest verify bathymetry-pack` to check the source and the float grid pins. Supply units and datum from the coverage metadata. [OGC GeoTIFF 1.1](https://docs.ogc.org/is/19-008r4/19-008r4.html)

### PostgreSQL and PostGIS

Set `PALIKOI_DATABASE_URL` in the environment or pass the name of a different variable after the request path. Remote connections use certificate-validated TLS. Use a database account with read access to the relevant relations. The connector constructs a single SELECT, quotes relation and column names, binds filter values and the row limit, and reads in a read-only repeatable-read transaction. Its evidence contains the request and returned rows with separate SHA-256 digests. Connection settings and credentials stay in the environment. [PostgreSQL transaction modes](https://www.postgresql.org/docs/current/sql-set-transaction.html) · [PostGIS EWKB](https://postgis.net/docs/ST_AsEWKB.html)

```json
{
  "format": "palikoi-postgresql-select/1",
  "source": "Laboratory assay snapshot",
  "schema": "public",
  "table": "assay",
  "columns": ["id", "sample", "silica"],
  "filters": [{"column": "sample", "value": "Quarry"}],
  "order_by": ["id"],
  "geometry": {"column": "geom", "postgis_schema": "public"},
  "limit": 500
}
```

Filters compare the PostgreSQL text representation of the column and support null. The optional PostGIS field returns the geometry's extended WKB and its SRID. The snapshot reports whether further records matched the selected rows.
