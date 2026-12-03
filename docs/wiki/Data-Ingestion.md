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

For arbitrary projected or geodetic CRSs, set `system` to `crs` (with `from_epsg`/`from_crs` and optional `to_epsg`/`to_crs`, defaulting to EPSG:4326) or `epsg` (with `epsg` and `direction` set to `inverse` or `forward`). The pure-Rust CRS engine implements exact forward and inverse ellipsoidal projections (WGS84, GRS80, Airy 1830, Clarke 1866 and custom `a_m`/`inv_f` ellipsoids) for Lambert Conformal Conic (1SP and 2SP), Albers Equal Area Conic, general Transverse Mercator (4th-order Krüger series), Polar Stereographic (Variant A and Variant B), and Web Mercator. It embeds an offline EPSG registry covering major national geological surveys (including BNG 27700, IRENET95 2157, Lambert-93 2154, ETRS89 LCC Europe 3034, SWEREF99 3006, TM35FIN 3067, CS92 2180, NZTM2000 2193, Conus/California/Alaska Albers 5070/3310/3338, Canada Atlas Lambert 3978/3979, NAD27 TX South Central 32040, Australian Albers 3577/9473, NSIDC/Antarctic/Arctic Polar Stereographic 3413/3031/3995, UPS 32661/32761, global UTM zones, and Web Mercator 3857), plus custom `from_crs`/`to_crs` parameter objects. General 7-parameter Bursa–Wolf / Helmert datum shifts support both `position_vector` and `coordinate_frame` conventions, and optional `"ntv2": {"path": "...", "sha256": "...", "inverse": false}` applies SHA-256-pinned little- or big-endian NTv2 `.gsb` shift grids with child sub-grid priority. [IOGP EPSG Guidance Note 7-2](https://epsg.org/guidance-notes.html)

GeoJSON FeatureCollections retain properties, identifiers and original coordinates in the pinned source. Atlas layers use two-dimensional geometry. KML placemarks and GPX waypoints, routes and tracks keep their original source bytes. LAS supports a single numeric log in LAS 2.0 or 3.0 with wrapped or unwrapped records and a declared null sentinel. Locate a log when the file provides both collar coordinates. The record reports the original measured-depth basis. It leaves missing log samples explicitly null. [RFC 7946](https://www.rfc-editor.org/rfc/rfc7946) · [OGC KML](https://www.ogc.org/standards/kml/) · [GPX schema](https://www.topografix.com/GPX/1/1/) · [CWLS LAS 2.0](https://www.cwls.org/wp-content/uploads/2017/02/Las2_Update_Jan2017.pdf)

## Cross-platform HTTPS capture

```sh
palikoi ingest fetch 'HTTPS_URL' response-pack [--max-bytes N] [--pagination none|ogc-features|erddap-offset|link-next] [--max-pages N] [--page-size N] [--auth-env VAR] [--auth-header NAME]
palikoi ingest verify response-pack
palikoi ingest sniff response-pack
palikoi ingest map response-pack mapping.json offline-data
```

Supply the publisher's complete HTTPS data URL, including query parameters needed by OGC services or ERDDAP. When `palikoi-ingest` is installed alongside `palikoi` (or configured via `PALIKOI_INGEST_BIN`), `palikoi ingest fetch` delegates to the cross-platform TLS/chunked HTTP client on macOS, Linux, and Windows, supporting configurable size caps up to 256 MiB and paginated capture (`ogc-features`, `erddap-offset`, `link-next`). Paginated captures emit `palikoi-ingest-response/2` with individual `page-NNNN.bin` files and a full page-digest + `combined_sha256` manifest verified by `palikoi ingest verify`. Single-page captures emit `palikoi-ingest-response/1` (`source.bin`) and remain compatible with `sniff` and `map`. Pass `--auth-env ENV_VAR` (and optional `--auth-header HEADER`) for bearer or API-key authentication; secrets are read from the environment only and scrubbed (`[REDACTED]`) from saved manifests. On macOS without `palikoi-ingest`, simple single-page HTTPS requests up to 16 MiB fall back to Foundation. [NOAA ERDDAP table formats](https://coastwatch.pfeg.noaa.gov/erddap/tabledap/documentation.html)

Use `palikoi ingest geojson response-pack survey-pack` for OGC API Features and GeoJSON responses from WFS or WMS GetFeatureInfo. In the macOS app, **Data sources → Fetch GeoJSON / OGC API URL into Palikoi…** (or **Grab map data for current view…**) fetches HTTPS GeoJSON directly into a verified pack under the local `Packs/` directory without opening a web browser. The `gml` subcommand reads simple geographic WFS features with an explicit or inherited CRS84 or EPSG:4326 URI. It applies the declared axis order and keeps the original XML. For a WCS `GetCoverage` response request a numeric north-up GeoTIFF in EPSG:4326 or a supported projected CRS and pass the response archive to the coverage adapter below. [OGC WFS 2.0](https://docs.ogc.org/is/09-025r2/09-025r2.html) · [OGC WMS FeatureInfo](https://docs.ogc.org/per/16-035.html) · [EMODnet WCS examples](https://emodnet.ec.europa.eu/en/emodnet-web-service-documentation)

The offline CLI and MCP paths work with local files. The root crate has zero library dependencies. Tables accept up to 256 columns and 500,000 fields. Atlas record and layer limits apply to spatial imports.

The MCP tools `sniff_data_file`, `preview_ingest_mapping`, `convert_coordinates`, and `verify_ingest_pack` are read-only. `create_ingest_pack` creates a new offline pack at an explicit destination. `extract_external_data` delegates structured extraction to `palikoi-ingest`, and `fetch_remote_dataset` requires a two-step preview (`plan_sha256`) and explicit approval (`approve_sha256`) before performing network I/O. The native macOS Import sheet also previews and saves `.xlsx`, `.sqlite`/`.db`, `.gpkg`, `.duckdb`, `.shp`, `.nc`/`.nc4`/`.h5`/`.hdf5`, `.parquet`, and `.tif`/`.tiff` files. [Agent integration](Agent-Integration.md) · [Quality screening](Data-Quality.md)

## Optional file and database extraction

Build the separate companion with `cargo build --manifest-path tools/palikoi-ingest/Cargo.toml --locked --offline` and a temporary Cargo target directory. It emits `palikoi-external-data-extract/1` JSON with input and output digests, and can be invoked directly or via `palikoi ingest extract MODE [ARGS...]`.

```sh
palikoi-ingest xlsx lab.xlsx 1 120 "Major oxides" "Trace elements"
palikoi-ingest sqlite samples.sqlite assays 500
palikoi-ingest geopackage regional.gpkg outcrops 500
palikoi-ingest duckdb regional.duckdb assays 500
palikoi-ingest sql query.json /path/to/db_or_env
palikoi-ingest shapefile regional.shp regional.dbf regional.prj
palikoi-ingest netcdf transect.nc temperature 10000
palikoi-ingest parquet samples.parquet 5000
palikoi-ingest coverage response-pack bathymetry-pack m "Lowest Astronomical Tide" surface-elevation [--band N] [--reproject bilinear|nearest]
palikoi-ingest postgresql assays-select.json
palikoi-ingest miniseed event.mseed 10000
palikoi-ingest sac station.sac 10000
palikoi-ingest segy line01.sgy 50 4000
```

- Seismic waveform adapters extract MiniSEED (SEED 2.4 Blockette 1000 int16/int32/f32/f64/Steim-1/Steim-2), SAC (auto-endian `NVHDR == 6` with `-12345` -> `null`), and SEG-Y rev 0/1 (IBM037 EBCDIC/ASCII reel headers + exact IBM 32-bit float/int/IEEE f32) with sample summary statistics and SHA-256 digests. [Seismology and inversion](Seismology-and-Inversion.md)

- Excel extraction preserves sheets, original cell addresses, merge ranges, cached values and formulas. Read merged values from their recorded origin cells.
- SQLite and GeoPackage read a bounded physical table from an immutable in-memory copy of a complete rollback-journal snapshot. GeoPackage receipts preserve CRS metadata and original geometry bytes. [SQLite snapshot format](https://sqlite.org/c3ref/deserialize.html) · [GeoPackage 1.4](https://www.geopackage.org/spec140/)
- DuckDB and generic SQL (`palikoi-sql-select/1`) execute one bounded read-only `SELECT` statement with strict identifier quoting, parameter validation, and row truncation reporting across `duckdb` (`-readonly -json`), `sqlite`, and `postgresql`.
- The Shapefile reader pairs geometry and attributes by record number. It retains the projection WKT, raw dBASE values and source component hashes. Its geometries use XY in the source CRS. [ESRI Shapefile specification](https://support.esri.com/en-us/technical-paper/esri-shapefile-technical-description-254)
- NetCDF extraction reads both classic CDF-1/CDF-2 and NetCDF-4 / HDF5 variables (including superblock v0–v3, contiguous/compact/chunked layouts, Shuffle/Deflate/Fletcher32 filters, sibling 1D coordinate variables, `scale_factor`, `add_offset`, `_FillValue`, and explicit `nodata_mask`). [NetCDF file formats](https://docs.unidata.ucar.edu/nug/current/file_format_specifications.html)
- Apache Parquet extraction reads Parquet v1/v2 (`UNCOMPRESSED`, `SNAPPY`, `GZIP`; `PLAIN` and `RLE_DICTIONARY`) while preserving physical/logical schema types, definition-level `null_bitmasks`, row-group metadata, and SHA-256 provenance. [Apache Parquet format](https://parquet.apache.org/docs/file-format/)
- The coverage adapter supports single- and multi-band numeric GeoTIFFs (Grayscale, RGB, RGBA, multiband; chunky or planar) in geographic or projected CRSs. Projected rasters record native grid geometry and reprojection provenance (`source_crs`, `native_bounds_m`, `resampling`, `corner_wgs84_lon_lat`) while resampling deterministically onto WGS84. A tagged NoData value becomes a missing cell. Use `palikoi ingest verify bathymetry-pack` to check the source and float grid pins. [OGC GeoTIFF 1.1](https://docs.ogc.org/is/19-008r4/19-008r4.html)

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
