#!/usr/bin/env python3
"""Convert original publisher vectors and numerical grids into Mantlume atlas packs.

This release preparation tool uses Fiona, PyProj, Shapely, NumPy, and Rasterio.
Mantlume itself reads the resulting packs with Rust's standard library.
"""

import argparse
import hashlib
import json
import math
import struct
from collections import defaultdict
from pathlib import Path

import fiona
import numpy as np
from pyproj import CRS, Transformer
from shapely import affinity, box, get_parts, make_valid
from shapely.geometry import LineString, Polygon


VECTOR_MAGIC = b"MTLV001\n"
GRID_MAGIC = b"MTLG001\n"
PALETTE = (
    (199, 151, 117), (184, 174, 114), (137, 183, 149), (100, 169, 158),
    (128, 167, 200), (163, 150, 193), (204, 142, 161), (173, 184, 145),
    (218, 185, 141), (125, 158, 166), (191, 117, 134), (170, 141, 113),
    (171, 183, 191), (189, 158, 202), (201, 146, 112), (145, 169, 196),
)


def json_bytes(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()


def raw_fields(data):
    return {
        key: value if isinstance(value, (str, int, bool)) or value is None
        else value if isinstance(value, float) and math.isfinite(value)
        else None if isinstance(value, float)
        else value.hex() if isinstance(value, bytes)
        else str(value)
        for key, value in data.items()
    }


def lookup_value(raw, fields, missing=()):
    for key in fields:
        value = raw.get(key)
        if value is not None and str(value).strip() not in ("", " ", "0", *missing):
            return str(value).strip()
    return ""


def read_joins(base, specs):
    tables = []
    for spec in specs:
        data = defaultdict(list)
        settings = {"layer": spec["table"]} if "table" in spec else {}
        if "encoding" in spec:
            settings["encoding"] = spec["encoding"]
        with fiona.open(base / spec["path"], **settings) as table:
            for record in table:
                item = raw_fields(record.properties)
                key = join_key(item[spec["key"]])
                if key:
                    data[key].append(item)
        tables.append((spec["name"], spec["feature_key"], data))
    return tables


def join_key(value):
    return "" if value is None else str(value).strip()


def source_rings(coordinates, convert):
    ring = np.asarray(coordinates, dtype="float64")
    if ring.ndim != 2 or ring.shape[1] < 2:
        raise ValueError("Expected a source ring or line in two dimensions.")
    x, y = convert(ring[:, 0], ring[:, 1])
    x, y = np.asarray(x), np.asarray(y)
    if not np.all(np.isfinite(x)) or not np.all(np.isfinite(y)):
        raise ValueError("The source projection returned a non-finite position.")
    if np.max(np.abs(y)) > 90.02 or np.max(np.abs(x)) > 540.:
        raise ValueError(f"Position is outside a geographic longitude/latitude frame: {max(abs(x))}, {max(abs(y))}")
    return np.column_stack((x, np.clip(y, -90., 90.)))


def cut_source_polygon(rings):
    """Preserve geometry across the longitude seam, including known polar rings."""
    if all(
        np.all(np.abs(r[:, 0]) <= 180.02) and np.all(np.abs(np.diff(r[:, 0])) <= 180.0)
        for r in rings
    ):
        return [[np.column_stack((np.clip(r[:, 0], -180., 180.), r[:, 1])) for r in rings]]

    continuous = []
    for ring in rings:
        x = np.rad2deg(np.unwrap(np.deg2rad(ring[:, 0])))
        y = ring[:, 1]
        if abs(x[-1] - x[0]) > 270.:
            pole = 90. if np.median(y) > 0 else -90.
            x = np.append(x, [x[-1], x[0], x[0]])
            y = np.append(y, [pole, pole, y[0]])
        else:
            x[-1] = x[0]
            y[-1] = y[0]
        if continuous:
            origin = continuous[0][:, 0].mean()
            x = x + 360. * round((origin - x.mean()) / 360.)
        continuous.append(np.column_stack((x, y)))
    polygon = Polygon(continuous[0], continuous[1:])
    if not polygon.is_valid:
        polygon = make_valid(polygon)
    left, _, right, _ = polygon.bounds
    result = []
    for turn in range(math.floor((left + 180.) / 360.), math.floor((right + 180.) / 360.) + 1):
        clipped = polygon.intersection(box(-180. + 360. * turn, -90., 180. + 360. * turn, 90.))
        for part in get_parts(clipped):
            if part.geom_type == "Polygon" and part.area > 0.:
                canonical = affinity.translate(part, xoff=-360. * turn)
                result.append([np.asarray(canonical.exterior.coords), *(np.asarray(h.coords) for h in canonical.interiors)])
    return result


def cut_source_line(line):
    if np.all(np.abs(line[:, 0]) <= 180.02) and np.all(np.abs(np.diff(line[:, 0])) <= 180.0):
        return [np.column_stack((np.clip(line[:, 0], -180., 180.), line[:, 1]))]
    x = np.rad2deg(np.unwrap(np.deg2rad(line[:, 0])))
    line = LineString(np.column_stack((x, line[:, 1])))
    left, _, right, _ = line.bounds
    result = []
    for turn in range(math.floor((left + 180.) / 360.), math.floor((right + 180.) / 360.) + 1):
        clipped = line.intersection(box(-180. + 360. * turn, -90., 180. + 360. * turn, 90.))
        for part in get_parts(clipped):
            if part.geom_type == "LineString" and part.length > 0.:
                result.append(np.asarray(affinity.translate(part, xoff=-360. * turn).coords))
    return result


def parts(geometry, convert, kind):
    shape = geometry.type
    coords = geometry.coordinates
    if kind == "polygons" and shape in ("Polygon", "MultiPolygon"):
        polygons = [coords] if shape == "Polygon" else coords
        groups = []
        for polygon in polygons:
            if polygon:
                groups.extend(cut_source_polygon([source_rings(ring, convert) for ring in polygon]))
        return [(index, ring) for index, polygon in enumerate(groups) for ring in polygon if len(ring) >= 4]
    if kind == "lines" and shape in ("LineString", "MultiLineString"):
        lines = [coords] if shape == "LineString" else coords
        return [(0, piece) for line in lines if len(line) >= 2 for piece in cut_source_line(source_rings(line, convert))]
    if kind == "points" and shape in ("Point", "MultiPoint"):
        points = [coords] if shape == "Point" else coords
        values = source_rings(points, convert)
        values[:, 0] = (values[:, 0] + 180.) % 360. - 180.
        return [(0, values)]
    raise ValueError(f"Unexpected {shape} geometry in {kind} layer.")


def coordinate_converter(crs, geographic, statistics):
    inverse = Transformer.from_crs(crs, geographic, always_xy=True, force_over=True)
    if crs.coordinate_operation is None or crs.coordinate_operation.method_name != "Robinson":
        return inverse.transform

    # ESRI's Robinson implementation places a few source boundary nodes a
    # short distance past PROJ's mathematical domain. Robinson's x coordinate
    # is linear in longitude at each latitude, so use the latitude-dependent rim.
    forward = Transformer.from_crs(geographic, crs, always_xy=True, force_over=True)
    meridian, equator = forward.transform(0., 0.)
    _, north = forward.transform(0., 90.)
    _, south = forward.transform(0., -90.)
    epsilon = abs(north - equator) * 1.e-10

    def robinson(x, y):
        clipped_y = np.clip(y, south + epsilon, north - epsilon)
        _, latitude = inverse.transform(np.full_like(clipped_y, meridian), clipped_y)
        boundary, _ = forward.transform(np.full_like(latitude, 180.), latitude)
        longitude = (x - meridian) / (boundary - meridian) * 180.
        clipped_x = np.clip(x, 2 * meridian - boundary, boundary)
        displacement = np.hypot(x - clipped_x, y - clipped_y)
        max_displacement = np.max(displacement)
        if max_displacement > 2500.:
            raise ValueError(f"Robinson boundary exceeds projection domain by {max_displacement:.1f} m.")
        statistics["rim_nodes"] += int(np.count_nonzero(displacement > 0.01))
        statistics["rim_max_adjustment_m"] = max(statistics["rim_max_adjustment_m"], max_displacement)
        latitude = np.where(y >= north - epsilon, 90., np.where(y <= south + epsilon, -90., latitude))
        return np.clip(longitude, -180., 180.), latitude

    return robinson


def write_vector(base, target, spec, body):
    set_options = {"layer": spec["table"]} if "table" in spec else {}
    if "encoding" in spec:
        set_options["encoding"] = spec["encoding"]
    joins = read_joins(base, spec.get("joins", []))
    kind = spec["kind"]
    with fiona.open(base / spec["path"], **set_options) as source, target.open("wb") as output:
        crs = CRS.from_wkt(source.crs_wkt)
        geographic = CRS.from_epsg(4326) if body == "Earth" else crs.geodetic_crs
        statistics = {"rim_nodes": 0, "rim_max_adjustment_m": 0.}
        convert = coordinate_converter(crs, geographic, statistics)
        output.write(VECTOR_MAGIC)
        output.write(struct.pack("<I", 0))
        count = 0
        vertices = 0
        omitted = 0
        filters = {key: spec[f"source_{key}"] for key in ("bbox", "where") if f"source_{key}" in spec}
        source_features = source.filter(*spec.get("source_range", []), **filters) if filters or "source_range" in spec else iter(source)
        for item in source_features:
            geometry_parts = parts(item.geometry, convert, kind) if item.geometry is not None else []
            if not geometry_parts:
                omitted += 1
            raw = raw_fields(item.properties)
            fields = {"original": raw}
            context = raw.copy()
            for name, key, values in joins:
                matches = values.get(join_key(raw.get(key)))
                if matches:
                    fields.setdefault("associated", {})[name] = matches
                    for column, value in matches[0].items():
                        if value is not None and value != "":
                            context.setdefault(column, value)
            code = lookup_value(context, spec.get("code_fields", []))
            label = lookup_value(context, spec.get("label_fields", []), spec.get("missing_labels", []))
            if not label and "compose" in spec:
                label = " · ".join(lookup_value(context, [key]) for key in spec["compose"] if lookup_value(context, [key]))
            fields["label"] = label or code or f"{spec['title']} {item.id}"
            if code:
                fields["code"] = code
            if "assay_field" in spec:
                assay = item.properties[spec["assay_field"]]
                fields["assay"] = json.loads(assay) if isinstance(assay, str) else assay
            color_key = lookup_value(context, spec.get("color_fields", [])) or code or fields["label"]
            index = int.from_bytes(hashlib.sha256(color_key.encode()).digest()[:2], "little")
            color = spec.get("colors", {}).get(code, spec.get("color", PALETTE[index % len(PALETTE)]))
            payload = json_bytes(fields)
            feature_id = int(raw[spec["feature_id_field"]] if "feature_id_field" in spec else item.id)
            if not (0 <= feature_id <= 4_294_967_295):
                raise ValueError("An input feature ID is outside the pack's supported range.")
            output.write(struct.pack("<I4BII", feature_id, *color, 0, len(payload), len(geometry_parts)))
            output.write(payload)
            for group, ring in geometry_parts:
                if kind == "polygons":
                    ring[-1] = ring[0]
                output.write(struct.pack("<II", group, len(ring)))
                output.write(ring.astype("<f8", copy=False).tobytes())
                vertices += len(ring)
            count += 1
        output.seek(8)
        output.write(struct.pack("<I", count))
    return {"features": count, "vertices": vertices, "empty_geometry": omitted, "source_crs": crs.to_wkt(), **statistics}


def write_grid(base, target, spec):
    input_path = base / spec["path"]
    if spec["input"] == "raw-i16":
        width, height = spec["width"], spec["height"]
        if input_path.stat().st_size != width * height * 2:
            raise ValueError(f"Unexpected signed 16-bit grid size in {input_path}")
        values = np.memmap(input_path, dtype=spec["dtype"], mode="r", shape=(height, width))
        with target.open("wb") as output:
            output.write(GRID_MAGIC + struct.pack("<II", width, height))
            for y in range(0, height, 64):
                block = values[y:y + 64]
                if spec.get("starts_at_greenwich", True):
                    block = np.concatenate((block[:, width // 2:], block[:, :width // 2]), axis=1)
                output.write(block.astype("<i2", copy=False).tobytes())
        return {"width": width, "height": height}
    import rasterio
    from rasterio.windows import Window
    with rasterio.open(input_path) as dataset, target.open("wb") as output:
        window = Window(*spec.get("native_window", (0, 0, dataset.width, dataset.height)))
        col, row, width, height = window.flatten()
        metadata = {"width": width, "height": height}
        scale, offset = 1.0, 0.0
        if spec["input"] == "native-grid":
            transform = dataset.transform
            if transform.b != 0 or transform.d != 0 or transform.a <= 0 or transform.e >= 0:
                raise ValueError("Expected a north-up native raster without rotation.")
            if min(col, row) < 0 or min(width, height) < 2 or col + width > dataset.width or row + height > dataset.height:
                raise ValueError("The native window must be inside the source raster.")
            crs = CRS.from_user_input(dataset.crs.to_wkt())
            if not crs.is_geographic and crs.coordinate_operation.method_name not in (
                "Equidistant Cylindrical", "Equidistant Cylindrical (Spherical)",
            ):
                raise ValueError("Native grids require geographic or equidistant cylindrical axes.")
            convert = Transformer.from_crs(crs, crs.geodetic_crs, always_xy=True)
            left, bottom, right, top = dataset.window_bounds(window)
            west, south = convert.transform(left, bottom, errcheck=True)
            east, north = convert.transform(right, top, errcheck=True)
            if not (-180 <= west < east <= 180 and -90 <= south < north <= 90):
                raise ValueError("A native grid cannot cross the geographic longitude seam.")
            metadata.update(bounds_east_degrees=[west, south, east, north], source_crs=crs.to_wkt())
            scale, offset = spec["sample_scale"], spec["sample_offset"]
            if not math.isfinite(scale) or scale <= 0.0 or not math.isfinite(offset):
                raise ValueError("Native encoding needs finite scaling and a positive increment.")
        elif width != height * 2 or tuple(dataset.bounds) != (-180., -90., 180., 90.):
            raise ValueError("Expected a north-up global geographic raster.")
        output.write(GRID_MAGIC + struct.pack("<II", width, height))
        for y in range(0, height, 64):
            data = dataset.read(1, window=Window(col, row + y, width, min(64, height-y)), masked=True)
            filled = np.rint((data.astype(np.float64).filled(np.nan) - offset) / scale)
            valid = np.isfinite(filled)
            if np.any((filled[valid] < -32767) | (filled[valid] > 32767)):
                raise ValueError("Raster data exceed signed int16 range.")
            output.write(np.where(valid, filled, -32768).astype("<i2").tobytes())
    return metadata


def build(base, destination, config):
    destination.mkdir(parents=True, exist_ok=False)
    output_layers = []
    for layer in config["layers"]:
        kind = layer["kind"]
        file = layer["id"] + (".mlg" if kind == "grid" else ".mlv")
        print(f"Preparing {layer['id']}", flush=True)
        metadata = write_grid(base, destination / file, layer) if kind == "grid" else write_vector(base, destination / file, layer, config["body"])
        published = {key: layer[key] for key in (
            "id", "title", "kind", "source", "source_url", "source_product", "source_crs", "license", "coverage", "scale",
            "description", "default_enabled", "record_schema", "units", "datum", "quantity", "sample_scale", "sample_offset", "display_low", "display_high",
        ) if key in layer}
        published.setdefault("source_crs", metadata.get("source_crs"))
        if "bounds_east_degrees" in metadata:
            published["bounds_east_degrees"] = metadata["bounds_east_degrees"]
        published["file"] = file
        output_layers.append(published)
        print(json.dumps({key: val for key, val in metadata.items() if key != "source_crs"}), flush=True)
    document = {key: config[key] for key in ("id", "title", "version", "body")}
    document.update({"format": "mantlume-atlas/1", "coordinates": "geographic-east-positive", "layers": output_layers})
    (destination / "manifest.json").write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sources", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("recipe", type=Path)
    args = parser.parse_args()
    config = json.loads(args.recipe.read_text(encoding="utf-8"))
    build(args.sources, args.destination, config)


if __name__ == "__main__":
    main()
