#!/usr/bin/env python3
"""Prepare the Hadley and Bradbury regional packs from pinned source products."""

import argparse
import csv
import hashlib
import json
import re
from pathlib import Path

import fiona
import numpy as np
import rasterio
from rasterio.windows import Window
from shapely.geometry import Polygon, mapping

from prepare_atlas import build


ROOT = Path(__file__).resolve().parents[1]
I723 = "https://services.arcgis.com/v01gqwM5QqNysAAi/ArcGIS/rest/services/Map_Features_I723/FeatureServer/64"
APOLLO = "https://anms.rsl.wustl.edu/arcgis/rest/services/Apollo/Apollo15_vec/MapServer/0"
LROC = "https://data.lroc.im-ldi.com/lroc/view_rdr_product/NAC_DTM_APOLLO15_2_E260N0036"
APXS = "https://pds-geosciences.wustl.edu/msl/msl-m-apxs-4_5-rdr-v1/mslapx_1xxx/data"
GEOLOCATION = "https://planetarydata.jpl.nasa.gov/img/data/msl/msl_places/data_localizations/localized_pos_demv2.csv"
GALE = "https://astrogeology.usgs.gov/search/map/mars_msl_gale_merged_dem_1m"
GALE_TIFF = "https://asc-pds-services.s3.us-west-2.amazonaws.com/mosaic/Mars/MSL/MSL_Gale_DEM_Mosaic_1m_v3.tif"
GALE_WINDOW = Window(17793, 26234, 2048, 2048)
GALE_WINDOW_SHA256 = "b4427890d08360cd86449fa29b341a6ee7cb8dae311ef2e6e949e669967ddc2b"
MOON_PRODUCT = "NAC_DTM_APOLLO15_2_E260N0036"
MOON_DATUM = "Height relative to the 1,737,400 m lunar reference sphere"
MARS_DATUM = "Mars MOLA areoid"
MARS_CRS = "+proj=longlat +R=3396190 +type=crs"
APXS_PRODUCTS = (
    ("a", 46, 46, "JM1", "APA_401575435RWP00460042100_______P1"),
    ("b", 47, 47, "JM2", "APA_401664752RWP00470042100_______P1"),
    ("c", 48, 47, "JM2n", "APA_401715030RWP00480042100_______P1"),
)
CHECKSUMS = {
    "imap723-64.geojson.esri": "28fbfe828c2ae65c21632b561ea17fc8fc2d77a4ce2bf36d7b883c0e201a9c66",
    "apollo-15-assay-locations.json": "ad8c6260182e4715d981a6e15edb1aaa799722fefcd8ea5c7973ec5951d8ea19",
    "NAC_DTM_APOLLO15_2_E260N0036.IMG": "d9d111a70c7b9a1e9288e8c6cb43a4a3585aafb11398efa13cd6ac7a653bdfdb",
    "localized_pos_demv2.csv": "a7b908fe3f9442c3c3552de3eeedae3d18ef105f5350fc53c1d0bcf5afe35d60",
    "jake-a.csv": "73b72f39db63928fbbfac44ac5400991add06a5027ba4e9e14a206910aaff749",
    "jake-a.lbl": "b61b6fd271960b8d6acac3cf2787177429765964ed7e55dd7b36c101ea87b2b2",
    "jake-b.csv": "a7c0b9dddee1d2fa154a8a8881a2bc9beeaf989f61dfe09bc74cdf9ba713636d",
    "jake-b.lbl": "33814613df56c6bc2baee85d9756b61655aa063d61cce3754af282d4d1e8470e",
    "jake-c.csv": "ac2cde3fab0088004536b4b077944bbd7156db54e6e7756443da84f8fafc23be",
    "jake-c.lbl": "c4276355e29c8d70cb6f852c35247d426e65d56d9357b0d5d9985728499bb4b0",
}


def verify(sources):
    for name, expected in CHECKSUMS.items():
        with (sources / name).open("rb") as source:
            if hashlib.file_digest(source, "sha256").hexdigest() != expected:
                raise ValueError(f"Source checksum differs for {name}")


def write_assays(path, crs, rows):
    schema = {"geometry": "Point", "properties": {"id": "int", "sample_id": "str", "assay": "str"}}
    with fiona.open(path, "w", driver="GPKG", crs_wkt=crs, schema=schema) as output:
        for id_, coordinate, assay in rows:
            output.write({
                "geometry": {"type": "Point", "coordinates": coordinate},
                "properties": {"id": id_, "sample_id": assay["sample_id"], "assay": json.dumps(assay)},
            })


def moon_assays(sources, work):
    locations = json.loads((sources / "apollo-15-assay-locations.json").read_text())
    sample = json.loads((ROOT / "examples/apollo-15555-trace.json").read_text())["starting_material"]
    measured = {
        "15555": (sample["name"], sample["source"], sample["trace_elements_ppm"]),
        "15556": (
            "Apollo 15 vesicular mare basalt 15556",
            "NASA Lunar Sample Compendium 15556, Table 1, first Ryder and Schuraytz (2001) INAA column. https://www.lpi.usra.edu/lunar/samples/atlas/compendium/15556r.pdf",
            {"La": 5.2, "Ce": 15.8, "Nd": 13.0, "Sm": 3.65, "Eu": 0.96, "Yb": 2.27,
             "Lu": 0.31, "Hf": 2.89, "Ta": 0.39, "Th": 0.46},
        ),
    }
    rows = []
    for feature in sorted(locations["features"], key=lambda feature: feature["attributes"]["OBJECTID"]):
        record = feature["attributes"]
        id_ = record["SampleID"]
        name, source, values = measured[id_]
        x, y = (feature["geometry"][axis] for axis in ("x", "y"))
        rows.append((record["OBJECTID"], (x, y), {
            "format": "mantlume-assay/1", "sample_id": id_, "name": name, "source": source,
            "analysis_method": "Instrumental neutron activation analysis (INAA)",
            "uncertainty": {"status": "unreported for this analytical column",
                            "note": "Different subsamples can have different concentrations."},
            "measurements": {"kind": "trace-elements", "units": "ppm", "values": values},
            "footprint": {
                "kind": "returned hand specimen",
                "station": "9a", "site": "Hadley Rille",
                "position_basis": "Apollo Analyst’s Notebook sample point registered to LROC imagery",
                "position_uncertainty_m": None,
                "source": APOLLO, "source_object_id": record["OBJECTID"],
                "source_easting_m": x, "source_northing_m": y,
                "collection_reference": "NASA SP-289, Figure 5-115",
            },
            "petrography": record["Details"],
        }))
    if len(rows) != len(measured):
        raise ValueError("The Apollo archive query must return both mapped specimens")
    path = work / "apollo-assays.gpkg"
    write_assays(path, locations["spatialReference"]["wkt"], rows)
    return path


def apxs_assays(sources, work):
    with (sources / "localized_pos_demv2.csv").open(newline="") as handle:
        locations = {(row["site"], row["drive"]): row for row in csv.DictReader(handle) if row["frame"] == "ROVER"}
    rows = []
    excluded = ("SO3", "Cl", "Ni", "Zn", "Br")
    for letter, sol, observation_sol, spot, product in APXS_PRODUCTS:
        label = (sources / f"jake-{letter}.lbl").read_text()
        motion = re.search(r"^ROVER_MOTION_COUNTER\s*=\s*\(([^)]+)\)", label, re.MULTILINE)[1].split(",")
        version = re.search(r'^PRODUCT_VERSION_ID\s*=\s*"([^"]+)"', label, re.MULTILINE)[1]
        if product != re.search(r'^PRODUCT_ID\s*=\s*"([^"]+)"', label, re.MULTILINE)[1]:
            raise ValueError(f"Unexpected APXS product for {spot}")
        location = locations[tuple(motion[:2])]
        coordinate = tuple(float(location[axis]) for axis in ("longitude", "planetocentric_latitude"))
        with (sources / f"jake-{letter}.csv").open(newline="") as handle:
            data = csv.reader(handle, skipinitialspace=True)
            next(data)
            measurements = {key.strip(): (float(value), float(precision)) for key, value, precision in data}
        product_url = f"{APXS}/sol{sol:05d}/{product.lower()}"
        rows.append((sol, coordinate, {
            "format": "mantlume-assay/1", "sample_id": f"Jake_M-{spot}", "name": f"Jake Matijevic {spot}",
            "source": f"NASA PDS APXS_RWP {product} {version}. {product_url}.csv",
            "analysis_method": "Curiosity APXS PIXE and X-ray fluorescence",
            "product_id": product, "product_version": version, "label_url": product_url + ".lbl",
            "pds_product_sol": sol, "observation_sol_schmidt_table_1": observation_sol,
            "target": "Jake_Matijevic", "iron_basis": "Total Fe reported as FeO*",
            "uncertainty": {"status": "PDS statistical precision in weight percent",
                            "wt_percent": {key: value[1] for key, value in measurements.items()},
                            "note": "A separate surface-dust correction is outside this calibrated archive value."},
            "measurements": {
                "kind": "apxs-oxides", "units": "wt_percent",
                "values": {key: value[0] for key, value in measurements.items() if key not in excluded},
                "excluded_wt_percent": {key: measurements[key][0] for key in excluded},
            },
            "footprint": {
                "kind": "APXS contact spot on float rock", "nominal_contact_diameter_m": 0.017,
                "reported_standoff_m": 0.0,
                "instrument_source": "Schmidt et al. (2014), section 3 and Table 1. https://doi.org/10.1002/2013JE004481",
                "map_position_basis": "PLACES DEM v2 rover origin for site and drive",
                "rover_motion_counter": [int(value) for value in motion],
                "rover_map_easting_m": float(location["easting"]),
                "rover_map_northing_m": float(location["northing"]),
                "geolocation_source": GEOLOCATION, "target_geodetic_offset_m": None,
            },
        }))
    path = work / "gale-assays.gpkg"
    write_assays(path, rasterio.crs.CRS.from_string(MARS_CRS).to_wkt(), rows)
    return path


def gale_units(work, trace):
    (x0, lon0), (x1, lon1) = trace["longitude_control"]
    (y0, lat0), (y1, lat1) = trace["latitude_control"]
    path = work / "gale-units.gpkg"
    schema = {"geometry": "Polygon", "properties": {"id": "int", "code": "str", "name": "str", "description": "str"}}
    with fiona.open(path, "w", driver="GPKG", crs=MARS_CRS, schema=schema) as output:
        for unit in trace["units"]:
            ring = [(lon0 + (x - x0) * (lon1 - lon0) / (x1 - x0), lat0 + (y - y0) * (lat1 - lat0) / (y1 - y0))
                    for x, y in unit["outline"]]
            polygon = Polygon(ring)
            if not polygon.is_valid:
                raise ValueError(f"Invalid plotted contour {unit['id']}")
            output.write({"geometry": mapping(polygon), "properties": {name: unit[name] for name in schema["properties"]}})
    return path


def gale_crop(source, work):
    target = work / "MSL_Gale_DEM_Mosaic_1m_v3-Bradbury.tif"
    with rasterio.Env(GDAL_DISABLE_READDIR_ON_OPEN="EMPTY_DIR"):
        with rasterio.open(source) as dataset:
            if (dataset.width, dataset.height, dataset.res, dataset.nodata) != (32980, 57440, (1.0, 1.0), -32767.0):
                raise ValueError("The Gale DEM mosaic layout differs from the published version 3 product")
            profile = dataset.profile
            profile.update(width=2048, height=2048, transform=dataset.window_transform(GALE_WINDOW),
                           compress="lzw", tiled=True, blockxsize=256, blockysize=256)
            values = dataset.read(1, window=GALE_WINDOW).astype(np.dtype("<f4"), copy=False)
            if hashlib.sha256(values.tobytes()).hexdigest() != GALE_WINDOW_SHA256:
                raise ValueError("The Bradbury native float samples differ from the verified mosaic window")
            with rasterio.open(target, "w", **profile) as out:
                out.write(values, 1)
                out.update_tags(AREA_OR_POINT="Point")
    return target


def pack(id_, title, body, layers):
    return {"id": id_, "title": title, "version": "1.0.0", "body": body, "layers": layers}


def layer(id_, title, kind, path, source, url, product, scale, coverage, description, **options):
    return {"id": id_, "title": title, "kind": kind, "path": str(path), "source": source,
            "source_url": url, "source_product": product, "scale": scale, "coverage": coverage,
            "description": description, "default_enabled": True, **options}


def prepare(sources, destination, gale_mosaic):
    verify(sources)
    destination.mkdir(parents=True, exist_ok=True)
    work = destination / "preparation"
    work.mkdir(exist_ok=False)
    moon = pack("moon-apollo15-hadley", "Apollo 15 · Hadley–Apennine", "Moon", [
        layer("i723-landing-units", "Apollo 15 mapped units", "polygons", sources / "imap723-64.geojson.esri",
              "USGS I-723, Howard (1971), digital map service layer 64", I723, "USGS I-723 / ArcGIS layer 64",
              "1:50,000", "Apollo 15 landing-site plate", "Publisher polygon geometry, interpreted before landing.",
              license="U.S. Geological Survey public-domain work. Credit USGS.", label_fields=["UnitName"],
              code_fields=["TYPE"], feature_id_field="OBJECTID"),
        layer("apollo15-trace-assays", "Apollo 15 returned samples", "points", moon_assays(sources, work),
              "NASA Lunar Sample Compendium and Apollo Analyst’s Notebook", APOLLO, "Apollo 15 samples 15555 and 15556",
              "Station 9A hand specimens", "Hadley Rille sampling station", "INAA trace-element concentrations and registered sample points.",
              license="Measured facts from NASA and source studies. Credit the compendium, original analyses and PDS Notebook.",
              record_schema="mantlume-assay/1", feature_id_field="id", label_fields=["sample_id"], assay_field="assay"),
        layer("lroc-apollo15-dtm", "LROC Apollo 15 terrain", "grid", sources / f"{MOON_PRODUCT}.IMG",
              "NASA LRO LROC, Arizona State University", LROC, MOON_PRODUCT + " v1.9", "5 m native pixels",
              "Apollo 15 landing site and surrounding terrain", "Native PDS IMG float elevations, encoded with 0.0625 m steps.",
              license="NASA PDS product. Credit NASA/GSFC/Arizona State University.", input="native-grid",
              units="m", datum=MOON_DATUM, quantity="surface-elevation", sample_scale=0.0625,
              sample_offset=-350.0, display_low=-2300.0, display_high=1400.0),
    ])
    trace = json.loads((ROOT / "tests/fixtures/gale-grotzinger2014.json").read_text())
    gale = pack("mars-gale-bradbury", "Curiosity · Gale and Bradbury", "Mars", [
        layer("gale-geomorphic-units", "Gale geomorphic units", "polygons", gale_units(work, trace),
              "Grotzinger et al. (2014), Figure 1B. Selected areas digitized by Mantlume.",
              "https://doi.org/10.1126/science.1242777", "Science 343 1242777, figure 1B trace/v1",
              "Published figure, about 35 m per rendered pixel", "Lower Peace Vallis fan and Bradbury Rise",
              "Generalized trace of six published classes; printed symbols and other uncertain areas limit traced coverage.",
              license="Mantlume geometry derived from unit boundaries in the cited publication. Original plate excluded.",
              label_fields=["name"], code_fields=["code"], feature_id_field="id",
              colors={unit["code"]: unit["color"] for unit in trace["units"]}),
        layer("curiosity-apxs", "Curiosity APXS rock observations", "points", apxs_assays(sources, work),
              "NASA PDS Curiosity APXS_RWP and PLACES DEM v2", APXS, "MSL-M-APXS-4_5-RDR-V1.0, Jake_M sols 46–48",
              "17 mm nominal contact; rover origins", "Bradbury Rise, Gale Crater",
              "Three calibrated measurements of two spots on Jake_M plotted at the shared rover origin.",
              license="NASA PDS data. Credit NASA/JPL and the Curiosity APXS team.",
              record_schema="mantlume-assay/1", feature_id_field="id", label_fields=["sample_id"], assay_field="assay"),
        layer("gale-bradbury-dtm", "Gale Bradbury terrain", "grid", gale_crop(gale_mosaic, work),
              "USGS Astrogeology, NASA and MSL Project", GALE, "MSL_Gale_DEM_Mosaic_1m_v3",
              "1 m native posts", "2,048 × 2,048 native pixels around Bradbury Landing",
              "Native mosaic window, zero-based column 17793 and row 26234. Encoded at 0.01 m steps.",
              license="USGS Planetary Data System Annex product. Credit NASA/JPL/University of Arizona/USGS.", input="native-grid",
              units="m", datum=MARS_DATUM, quantity="surface-elevation", sample_scale=0.01,
              sample_offset=-4510.0, display_low=-4530.0, display_high=-4490.0),
    ])
    for config in (moon, gale):
        build(sources, destination / config["id"], config)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sources", type=lambda value: Path(value).resolve())
    parser.add_argument("destination", type=lambda value: Path(value).resolve())
    parser.add_argument("--gale-mosaic", default="/vsicurl/" + GALE_TIFF, help="Local copy of the published mosaic or GDAL source URI")
    args = parser.parse_args()
    prepare(args.sources, args.destination, args.gale_mosaic)
