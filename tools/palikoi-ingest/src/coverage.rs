//! Read single- or multi-band numeric GeoTIFF coverages in geographic or projected CRSs,
//! preserving pixel registration, NoData masks, and reprojection provenance.

use super::Result;
use palikoi::{
    CoverageBand, CoverageSource, CrsDefinition, Ellipsoid, MultiBandCoverage, Projection, WGS84,
    lookup_epsg, transform_wgs84_to_xy, transform_xy_to_wgs84,
};
use serde_json::json;
use std::{io::Cursor, path::Path};
use tiff::{
    ColorType,
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
};

type Raster<'a> = Decoder<Cursor<&'a [u8]>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Resampling {
    Bilinear,
    Nearest,
}

impl Resampling {
    pub(super) fn parse(s: &str) -> Result<Self> {
        match s {
            "bilinear" => Ok(Self::Bilinear),
            "nearest" => Ok(Self::Nearest),
            _ => Err("Choose bilinear or nearest for --reproject.".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Bilinear => "bilinear",
            Self::Nearest => "nearest",
        }
    }
}

enum GeoKeyValue {
    Short(u16),
    Double(f64),
}

fn geokey_map(
    keys: &[u16],
    doubles: Option<&[f64]>,
) -> Result<std::collections::BTreeMap<u16, GeoKeyValue>> {
    let [1, 1, _, count, entries @ ..] = keys else {
        return Err("Invalid GeoTIFF key directory header.".into());
    };
    let (entries, rest) = entries.as_chunks::<4>();
    if !rest.is_empty() || usize::from(*count) != entries.len() {
        return Err("GeoTIFF key count differs from the key directory.".into());
    }
    let mut map = std::collections::BTreeMap::new();
    for &[id, tag_loc, val_count, val_offset] in entries {
        if val_count != 1 {
            continue;
        }
        let val = if tag_loc == 0 {
            GeoKeyValue::Short(val_offset)
        } else if tag_loc == 34736 {
            let d = doubles
                .and_then(|arr| arr.get(usize::from(val_offset)))
                .copied()
                .ok_or("GeoTIFF GeoDoubleParamsTag index out of bounds.")?;
            GeoKeyValue::Double(d)
        } else {
            continue;
        };
        map.insert(id, val);
    }
    Ok(map)
}

fn key_short(map: &std::collections::BTreeMap<u16, GeoKeyValue>, id: u16) -> Option<u16> {
    match map.get(&id) {
        Some(GeoKeyValue::Short(v)) => Some(*v),
        _ => None,
    }
}

fn key_double(map: &std::collections::BTreeMap<u16, GeoKeyValue>, id: u16) -> Option<f64> {
    match map.get(&id) {
        Some(GeoKeyValue::Double(v)) => Some(*v),
        _ => None,
    }
}

fn resolve_geotiff_crs(decoder: &mut Raster<'_>) -> Result<(CrsDefinition, String)> {
    let keys = decoder.get_tag_u16_vec(Tag::GeoKeyDirectoryTag)?;
    let doubles = decoder
        .find_tag(Tag::GeoDoubleParamsTag)?
        .map(|t| t.into_f64_vec())
        .transpose()?;
    let map = geokey_map(&keys, doubles.as_deref())?;
    let model_type = key_short(&map, 1024).ok_or("GeoTIFF missing GTModelTypeGeoKey (1024).")?;
    match model_type {
        2 => {
            let epsg = u32::from(key_short(&map, 2048).unwrap_or(4326));
            let crs = lookup_epsg(epsg)
                .ok_or_else(|| format!("Unsupported geographic GeoTIFF EPSG:{epsg}."))?;
            Ok((crs, format!("EPSG:{epsg}")))
        }
        1 => {
            if let Some(pcs) = key_short(&map, 3072)
                && pcs != 32767
            {
                let crs = lookup_epsg(u32::from(pcs))
                    .ok_or_else(|| format!("Unsupported projected GeoTIFF EPSG:{pcs}."))?;
                return Ok((crs, format!("EPSG:{pcs}")));
            }
            // User-defined projected CRS via GeoKeys 3075..3094
            let coord_trans = key_short(&map, 3075)
                .ok_or("User-defined projected GeoTIFF missing ProjCoordTransGeoKey (3075).")?;
            let lat0 = key_double(&map, 3081).unwrap_or(0.0);
            let lon0 = key_double(&map, 3080).unwrap_or(0.0);
            let fe = key_double(&map, 3082).unwrap_or(0.0);
            let fn_m = key_double(&map, 3083).unwrap_or(0.0);
            let k0 = key_double(&map, 3092).unwrap_or(1.0);
            let lat1 = key_double(&map, 3078).unwrap_or(lat0);
            let lat2 = key_double(&map, 3079).unwrap_or(lat1);
            let geog = u32::from(key_short(&map, 2048).unwrap_or(4326));
            let base = lookup_epsg(geog).unwrap_or(CrsDefinition {
                epsg: Some(4326),
                name: "WGS 84".into(),
                datum: "WGS84".into(),
                ellipsoid: WGS84,
                projection: Projection::Geographic,
                to_wgs84: None,
            });
            let ellipsoid: Ellipsoid = base.ellipsoid;
            let projection = match coord_trans {
                1 => Projection::TransverseMercator {
                    lat0_deg: lat0,
                    lon0_deg: lon0,
                    k0,
                    false_easting_m: fe,
                    false_northing_m: fn_m,
                },
                8 => Projection::Lcc2Sp {
                    lat0_deg: lat0,
                    lon0_deg: lon0,
                    lat1_deg: lat1,
                    lat2_deg: lat2,
                    false_easting_m: fe,
                    false_northing_m: fn_m,
                },
                9 => Projection::Lcc1Sp {
                    lat0_deg: lat0,
                    lon0_deg: lon0,
                    k0,
                    false_easting_m: fe,
                    false_northing_m: fn_m,
                },
                11 => Projection::AlbersEqualArea {
                    lat0_deg: lat0,
                    lon0_deg: lon0,
                    lat1_deg: lat1,
                    lat2_deg: lat2,
                    false_easting_m: fe,
                    false_northing_m: fn_m,
                },
                15 => Projection::PolarStereographicVariantA {
                    north: lat0 >= 0.0,
                    lon0_deg: lon0,
                    k0,
                    false_easting_m: fe,
                    false_northing_m: fn_m,
                },
                _ => {
                    return Err(format!(
                        "Unsupported user-defined GeoTIFF ProjCoordTransGeoKey {coord_trans}."
                    )
                    .into());
                }
            };
            Ok((
                CrsDefinition {
                    epsg: None,
                    name: "GeoTIFF Custom Projected CRS".into(),
                    datum: base.datum,
                    ellipsoid,
                    projection,
                    to_wgs84: base.to_wgs84,
                },
                "GeoTIFF user-defined projected CRS".into(),
            ))
        }
        other => Err(format!("Unsupported GeoTIFF GTModelTypeGeoKey {other}.").into()),
    }
}

fn axes(decoder: &mut Raster<'_>) -> Result<(f64, f64, f64, f64)> {
    if let Some(transform) = decoder.find_tag(Tag::ModelTransformationTag)? {
        let matrix = transform.into_f64_vec()?;
        let [
            dx,
            0.0,
            0.0,
            x,
            0.0,
            dy,
            0.0,
            y,
            _,
            _,
            _,
            _,
            0.0,
            0.0,
            0.0,
            1.0,
        ] = matrix.as_slice()
        else {
            return Err("Request a north-up GeoTIFF without rotation or shear.".into());
        };
        if decoder.find_tag(Tag::ModelTiepointTag)?.is_some()
            || decoder.find_tag(Tag::ModelPixelScaleTag)?.is_some()
        {
            return Err(
                "GeoTIFF must use either an affine transform or a tiepoint with scale.".into(),
            );
        }
        return Ok((*x, *y, *dx, -*dy));
    }
    let scales = decoder.get_tag_f64_vec(Tag::ModelPixelScaleTag)?;
    let ties = decoder.get_tag_f64_vec(Tag::ModelTiepointTag)?;
    let [dx, dy, _] = scales.as_slice() else {
        return Err("Use a GeoTIFF with horizontal pixel scale.".into());
    };
    let [i, j, _, x, y, _] = ties.as_slice() else {
        return Err("Use a GeoTIFF with a single declared grid origin tiepoint.".into());
    };
    Ok((x - i * dx, y + j * dy, *dx, *dy))
}

fn native_bounds_and_registration(
    decoder: &mut Raster<'_>,
    width: u32,
    height: u32,
) -> Result<([f64; 4], (f64, f64), &'static str)> {
    let keys = decoder.get_tag_u16_vec(Tag::GeoKeyDirectoryTag)?;
    let doubles = decoder
        .find_tag(Tag::GeoDoubleParamsTag)?
        .map(|t| t.into_f64_vec())
        .transpose()?;
    let map = geokey_map(&keys, doubles.as_deref())?;
    let registration = match key_short(&map, 1025).unwrap_or(1) {
        1 => "RasterPixelIsArea",
        2 => "RasterPixelIsPoint",
        _ => return Err("Unsupported GeoTIFF pixel registration.".into()),
    };
    let (mut west, mut north, dx, dy) = axes(decoder)?;
    if !dx.is_finite() || !dy.is_finite() || dx <= 0.0 || dy <= 0.0 {
        return Err("GeoTIFF needs east-increasing columns and north-to-south rows.".into());
    }
    if registration == "RasterPixelIsPoint" {
        west -= dx / 2.0;
        north += dy / 2.0;
    }
    let east = west + dx * f64::from(width);
    let south = north - dy * f64::from(height);
    Ok(([west, south, east, north], (dx, dy), registration))
}

fn decode_interleaved_samples(
    decoder: &mut Raster<'_>,
    nodata: Option<f64>,
    band_count: usize,
) -> Result<Vec<Vec<f64>>> {
    fn integer<T: Into<f64>>(values: Vec<T>) -> Vec<f64> {
        values.into_iter().map(Into::into).collect()
    }
    let mut flat = match decoder.read_image()? {
        DecodingResult::U8(values) => integer(values),
        DecodingResult::I8(values) => integer(values),
        DecodingResult::U16(values) => integer(values),
        DecodingResult::I16(values) => integer(values),
        DecodingResult::U32(values) => integer(values),
        DecodingResult::I32(values) => integer(values),
        DecodingResult::F16(values) => values.into_iter().map(|value| value.to_f64()).collect(),
        DecodingResult::F32(values) => {
            let typed_nodata = nodata.map(|value| value as f32);
            values
                .into_iter()
                .map(|value| {
                    if Some(value) == typed_nodata {
                        f64::NAN
                    } else {
                        f64::from(value)
                    }
                })
                .collect()
        }
        DecodingResult::F64(values) => values,
        _ => {
            return Err("Request integer samples up to 32 bits, or floating-point samples.".into());
        }
    };
    if let Some(nodata) = nodata {
        for value in &mut flat {
            if *value == nodata {
                *value = f64::NAN;
            }
        }
    }
    if band_count == 1 {
        return Ok(vec![flat]);
    }
    let pixels = flat.len() / band_count;
    if pixels * band_count != flat.len() {
        return Err("Multi-band GeoTIFF sample count is not divisible by band count.".into());
    }
    let planar = decoder
        .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)?
        .unwrap_or(1);
    let mut bands = vec![Vec::with_capacity(pixels); band_count];
    if planar == 2 {
        for (b, band) in bands.iter_mut().enumerate() {
            band.extend_from_slice(&flat[b * pixels..(b + 1) * pixels]);
        }
    } else {
        for pixel in flat.chunks_exact(band_count) {
            for (b, &val) in pixel.iter().enumerate() {
                bands[b].push(val);
            }
        }
    }
    Ok(bands)
}

fn reproject_band(
    src: &[f64],
    src_w: u32,
    src_h: u32,
    native_bounds: [f64; 4],
    crs: &CrsDefinition,
    wgs_bounds: [f64; 4],
    resampling: Resampling,
) -> Result<Vec<f64>> {
    let [nx0, ny0, nx1, ny1] = native_bounds;
    let ndx = (nx1 - nx0) / f64::from(src_w);
    let ndy = (ny1 - ny0) / f64::from(src_h);
    let [west, south, east, north] = wgs_bounds;
    let dlon = (east - west) / f64::from(src_w);
    let dlat = (north - south) / f64::from(src_h);
    let w = src_w as usize;
    let h = src_h as usize;
    let mut out = vec![f64::NAN; w * h];

    let sample_at = |ix: isize, iy: isize| -> f64 {
        if ix < 0 || iy < 0 || ix >= w as isize || iy >= h as isize {
            f64::NAN
        } else {
            src[iy as usize * w + ix as usize]
        }
    };

    for row in 0..h {
        let lat = north - (row as f64 + 0.5) * dlat;
        for col in 0..w {
            let lon = west + (col as f64 + 0.5) * dlon;
            let Ok((x, y)) = transform_wgs84_to_xy(lat, lon, crs, None) else {
                continue;
            };
            let fx = (x - nx0) / ndx - 0.5;
            let fy = (ny1 - y) / ndy - 0.5;
            if fx < -0.5 || fy < -0.5 || fx > w as f64 - 0.5 || fy > h as f64 - 0.5 {
                continue;
            }
            let val = match resampling {
                Resampling::Nearest => {
                    let ix = fx.round().clamp(0.0, (w - 1) as f64) as isize;
                    let iy = fy.round().clamp(0.0, (h - 1) as f64) as isize;
                    sample_at(ix, iy)
                }
                Resampling::Bilinear => {
                    let fx_c = fx.clamp(0.0, (w - 1) as f64);
                    let fy_c = fy.clamp(0.0, (h - 1) as f64);
                    let x0 = (fx_c.floor() as usize).min(w - 2);
                    let y0 = (fy_c.floor() as usize).min(h - 2);
                    let tx = fx_c - x0 as f64;
                    let ty = fy_c - y0 as f64;
                    let v00 = sample_at(x0 as isize, y0 as isize);
                    let v10 = sample_at((x0 + 1) as isize, y0 as isize);
                    let v01 = sample_at(x0 as isize, (y0 + 1) as isize);
                    let v11 = sample_at((x0 + 1) as isize, (y0 + 1) as isize);
                    if v00.is_finite() && v10.is_finite() && v01.is_finite() && v11.is_finite() {
                        let top = (1.0 - tx) * v00 + tx * v10;
                        let bot = (1.0 - tx) * v01 + tx * v11;
                        (1.0 - ty) * top + ty * bot
                    } else {
                        let ix = fx_c.round().clamp(0.0, (w - 1) as f64) as isize;
                        let iy = fy_c.round().clamp(0.0, (h - 1) as f64) as isize;
                        sample_at(ix, iy)
                    }
                }
            };
            out[row * w + col] = val;
        }
    }
    Ok(out)
}

fn wgs84_bounds_from_projected(
    native_bounds: [f64; 4],
    crs: &CrsDefinition,
) -> Result<([f64; 4], Vec<[f64; 2]>)> {
    let [nx0, ny0, nx1, ny1] = native_bounds;
    let corners_xy = [[nx0, ny1], [nx1, ny1], [nx1, ny0], [nx0, ny0]];
    let mut corners_wgs = Vec::with_capacity(4);
    for [x, y] in corners_xy {
        let (lat, lon) = transform_xy_to_wgs84(x, y, crs, None)?;
        corners_wgs.push([lon, lat]);
    }
    let mut west = f64::INFINITY;
    let mut south = f64::INFINITY;
    let mut east = f64::NEG_INFINITY;
    let mut north = f64::NEG_INFINITY;
    let steps = 16usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        for (x, y) in [
            (nx0 + t * (nx1 - nx0), ny0),
            (nx0 + t * (nx1 - nx0), ny1),
            (nx0, ny0 + t * (ny1 - ny0)),
            (nx1, ny0 + t * (ny1 - ny0)),
        ] {
            let (lat, lon) = transform_xy_to_wgs84(x, y, crs, None)?;
            west = west.min(lon);
            east = east.max(lon);
            south = south.min(lat);
            north = north.max(lat);
        }
    }
    Ok(([west, south, east, north], corners_wgs))
}

#[cfg(test)]
fn decode(
    bytes: &[u8],
    units: &str,
    datum: &str,
    quantity: Option<String>,
) -> Result<palikoi::GeographicCoverage> {
    let multi = decode_multiband(bytes, units, datum, quantity, None, Resampling::Bilinear)?;
    Ok(palikoi::GeographicCoverage {
        width: multi.width,
        height: multi.height,
        bounds: multi.bounds,
        samples: multi
            .bands
            .into_iter()
            .next()
            .ok_or("No band decoded.")?
            .samples,
        units: multi.units,
        datum: multi.datum,
        quantity: multi.quantity,
        source_format: multi.source_format,
        pixel_registration: multi.pixel_registration,
        algorithm: multi.algorithm,
    })
}

fn decode_multiband(
    bytes: &[u8],
    units: &str,
    datum: &str,
    quantity: Option<String>,
    selected_band: Option<usize>,
    resampling: Resampling,
) -> Result<MultiBandCoverage> {
    let mut decoder = Decoder::new(Cursor::new(bytes))?.with_limits(Limits::default());
    let (width, height) = decoder.dimensions()?;
    let band_count = match decoder.colortype()? {
        ColorType::Gray(_) => 1usize,
        ColorType::RGB(_) => 3usize,
        ColorType::RGBA(_) => 4usize,
        ColorType::Multiband { num_samples, .. } => usize::from(num_samples),
        _ => return Err("Choose a grayscale, RGB, RGBA or multiband numeric GeoTIFF.".into()),
    };
    if band_count == 0 || band_count > 32 {
        return Err("GeoTIFF supports 1–32 numeric bands.".into());
    }
    if width < 2
        || height < 2
        || u64::from(width) * u64::from(height) * band_count as u64 > 20_000_000
        || u64::from(width) * u64::from(height) > 5_000_000
    {
        return Err(
            "Request a GeoTIFF region with up to five million cells per band and at least two cells per axis."
                .into(),
        );
    }
    if decoder
        .find_tag_unsigned::<u16>(Tag::Orientation)?
        .unwrap_or(1)
        != 1
    {
        return Err("Choose a north-up GeoTIFF in standard orientation (Orientation=1).".into());
    }
    if let Some(b) = selected_band
        && (b == 0 || b > band_count)
    {
        return Err(format!("Requested band {b} exceeds GeoTIFF band count {band_count}.").into());
    }

    let (crs, crs_label) = resolve_geotiff_crs(&mut decoder)?;
    let (native_bounds, (dx, dy), registration) =
        native_bounds_and_registration(&mut decoder, width, height)?;
    let nodata = decoder
        .find_tag(Tag::GdalNodata)?
        .map(|tag| -> Result<f64> { Ok(tag.into_string()?.trim().parse()?) })
        .transpose()?;
    let raw_bands = decode_interleaved_samples(&mut decoder, nodata, band_count)?;

    let indices: Vec<usize> = if let Some(b) = selected_band {
        vec![b - 1]
    } else {
        (0..band_count).collect()
    };

    let (wgs_bounds, reprojection_provenance_json, bands, algorithm) =
        if matches!(crs.projection, Projection::Geographic) && crs.to_wgs84.is_none() {
            let selected = indices
                .into_iter()
                .map(|idx| CoverageBand {
                    band_index: idx + 1,
                    samples: raw_bands[idx].clone(),
                })
                .collect();
            let algo = if band_count == 1 {
                "geotiff-north-up-float-coverage/v1"
            } else {
                "geotiff-multiband-float-coverage/v1"
            };
            (native_bounds, None, selected, algo.to_owned())
        } else {
            let (wgs_bounds, corners_wgs84) = wgs84_bounds_from_projected(native_bounds, &crs)?;
            let mut reprojected = Vec::with_capacity(indices.len());
            for idx in indices {
                let samples = reproject_band(
                    &raw_bands[idx],
                    width,
                    height,
                    native_bounds,
                    &crs,
                    wgs_bounds,
                    resampling,
                )?;
                reprojected.push(CoverageBand {
                    band_index: idx + 1,
                    samples,
                });
            }
            let prov = json!({
                "source_crs": crs.name,
                "source_crs_label": crs_label,
                "source_epsg": crs.epsg,
                "target_crs": "EPSG:4326",
                "resampling": resampling.as_str(),
                "native_width": width,
                "native_height": height,
                "native_bounds_m": native_bounds,
                "native_pixel_scale": [dx, dy],
                "corner_wgs84_lon_lat": corners_wgs84,
            })
            .to_string();
            (
                wgs_bounds,
                Some(prov),
                reprojected,
                "geotiff-projected-reprojected-coverage/v1".to_owned(),
            )
        };

    Ok(MultiBandCoverage {
        width,
        height,
        bounds: wgs_bounds,
        bands,
        units: units.to_owned(),
        datum: datum.to_owned(),
        quantity,
        source_format: "GeoTIFF".into(),
        pixel_registration: registration.into(),
        algorithm,
        source_crs: crs_label,
        reprojection_provenance_json,
    })
}

pub(super) fn publish(
    path: &Path,
    output: &Path,
    units: &str,
    datum: &str,
    quantity: Option<String>,
    band: Option<usize>,
    reproject: Resampling,
) -> Result<String> {
    let source = CoverageSource::open(path)?;
    let grid = decode_multiband(source.bytes(), units, datum, quantity, band, reproject)?;
    Ok(source.publish_multiband(grid, output)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use palikoi::{project_forward, project_inverse};
    use tiff::encoder::{
        Compression, DeflateLevel, TiffEncoder,
        colortype::{Gray32Float, RGB32Float},
    };

    #[test]
    fn decodes_deflate_and_sample_registration_without_quantization() {
        for point in [false, true] {
            let mut file = Cursor::new(Vec::new());
            let mut encoder = TiffEncoder::new(&mut file)
                .unwrap()
                .with_compression(Compression::Deflate(DeflateLevel::Balanced));
            let mut image = encoder.new_image::<Gray32Float>(2, 2).unwrap();
            let tags = image.encoder();
            tags.write_tag(
                Tag::GeoKeyDirectoryTag,
                &[
                    1_u16,
                    1,
                    1,
                    3,
                    1024,
                    0,
                    1,
                    2,
                    1025,
                    0,
                    1,
                    if point { 2 } else { 1 },
                    2048,
                    0,
                    1,
                    4326,
                ][..],
            )
            .unwrap();
            tags.write_tag(Tag::ModelPixelScaleTag, &[0.5_f64, 0.25, 0.0][..])
                .unwrap();
            tags.write_tag(
                Tag::ModelTiepointTag,
                &[0.0_f64, 0.0, 0.0, -4.0, 51.0, 0.0][..],
            )
            .unwrap();
            tags.write_tag(Tag::GdalNodata, "-9999.25").unwrap();
            image
                .write_data(&[0.125, -9999.25, -0.375, 2.0625])
                .unwrap();
            let grid = decode(file.get_ref(), "m", "test datum", None).unwrap();
            assert_eq!(
                grid.bounds,
                if point {
                    [-4.25, 50.625, -3.25, 51.125]
                } else {
                    [-4.0, 50.5, -3.0, 51.0]
                }
            );
            assert_eq!(grid.samples[0], 0.125);
            assert!(grid.samples[1].is_nan());
            assert_eq!(&grid.samples[2..], &[-0.375, 2.0625]);
        }
    }

    #[test]
    fn decodes_multiband_and_projected_epsg32631_geotiff_with_provenance() {
        // 3-band RGB32Float geographic GeoTIFF
        let mut rgb_file = Cursor::new(Vec::new());
        {
            let mut encoder = TiffEncoder::new(&mut rgb_file).unwrap();
            let mut image = encoder.new_image::<RGB32Float>(2, 2).unwrap();
            let tags = image.encoder();
            tags.write_tag(
                Tag::GeoKeyDirectoryTag,
                &[1_u16, 1, 1, 2, 1024, 0, 1, 2, 2048, 0, 1, 4326][..],
            )
            .unwrap();
            tags.write_tag(Tag::ModelPixelScaleTag, &[0.5_f64, 0.5, 0.0][..])
                .unwrap();
            tags.write_tag(
                Tag::ModelTiepointTag,
                &[0.0_f64, 0.0, 0.0, 1.0, 46.0, 0.0][..],
            )
            .unwrap();
            tags.write_tag(Tag::GdalNodata, "-999.0").unwrap();
            // 4 pixels * 3 bands
            image
                .write_data(&[
                    1.0, 10.0, 100.0, 2.0, -999.0, 200.0, 3.0, 30.0, 300.0, 4.0, 40.0, 400.0,
                ])
                .unwrap();
        }
        let multi = decode_multiband(
            rgb_file.get_ref(),
            "reflectance",
            "WGS84",
            Some("ASTER".into()),
            None,
            Resampling::Bilinear,
        )
        .unwrap();
        assert_eq!(multi.bands.len(), 3);
        assert_eq!(multi.bands[0].samples, vec![1.0, 2.0, 3.0, 4.0]);
        assert!(multi.bands[1].samples[1].is_nan());
        assert_eq!(multi.bands[2].samples, vec![100.0, 200.0, 300.0, 400.0]);

        // Projected EPSG:32631 (UTM 31N) GeoTIFF
        let utm31 = lookup_epsg(32631).unwrap();
        let (x0, y1) = project_forward(49.0, 2.0, utm31.ellipsoid, utm31.projection).unwrap();
        let mut utm_file = Cursor::new(Vec::new());
        {
            let mut encoder = TiffEncoder::new(&mut utm_file).unwrap();
            let mut image = encoder.new_image::<Gray32Float>(4, 4).unwrap();
            let tags = image.encoder();
            tags.write_tag(
                Tag::GeoKeyDirectoryTag,
                &[1_u16, 1, 1, 2, 1024, 0, 1, 1, 3072, 0, 1, 32631][..],
            )
            .unwrap();
            tags.write_tag(Tag::ModelPixelScaleTag, &[1000.0_f64, 1000.0, 0.0][..])
                .unwrap();
            tags.write_tag(Tag::ModelTiepointTag, &[0.0_f64, 0.0, 0.0, x0, y1, 0.0][..])
                .unwrap();
            let vals: Vec<f32> = (0..16).map(|i| 100.0 + i as f32).collect();
            image.write_data(&vals).unwrap();
        }
        let proj_cov = decode_multiband(
            utm_file.get_ref(),
            "m",
            "WGS84",
            Some("Elevation".into()),
            None,
            Resampling::Bilinear,
        )
        .unwrap();
        assert_eq!(proj_cov.source_crs, "EPSG:32631");
        let prov: serde_json::Value =
            serde_json::from_str(proj_cov.reprojection_provenance_json.as_deref().unwrap())
                .unwrap();
        assert_eq!(prov["source_epsg"], 32631);
        assert_eq!(prov["target_crs"], "EPSG:4326");
        let (exp_lat, exp_lon) =
            project_inverse(x0, y1, utm31.ellipsoid, utm31.projection).unwrap();
        assert!((prov["corner_wgs84_lon_lat"][0][0].as_f64().unwrap() - exp_lon).abs() < 1e-9);
        assert!((prov["corner_wgs84_lon_lat"][0][1].as_f64().unwrap() - exp_lat).abs() < 1e-9);
        assert!(proj_cov.bands[0].samples.iter().any(|v| v.is_finite()));

        // Projected EPSG:3857 (Web Mercator) GeoTIFF + byte-for-byte publish replay
        let wm = lookup_epsg(3857).unwrap();
        let (wx0, wy1) = project_forward(45.0, 2.0, wm.ellipsoid, wm.projection).unwrap();
        let mut wm_file = Cursor::new(Vec::new());
        {
            let mut encoder = TiffEncoder::new(&mut wm_file).unwrap();
            let mut image = encoder.new_image::<Gray32Float>(4, 4).unwrap();
            let tags = image.encoder();
            tags.write_tag(
                Tag::GeoKeyDirectoryTag,
                &[1_u16, 1, 1, 2, 1024, 0, 1, 1, 3072, 0, 1, 3857][..],
            )
            .unwrap();
            tags.write_tag(Tag::ModelPixelScaleTag, &[5000.0_f64, 5000.0, 0.0][..])
                .unwrap();
            tags.write_tag(
                Tag::ModelTiepointTag,
                &[0.0_f64, 0.0, 0.0, wx0, wy1, 0.0][..],
            )
            .unwrap();
            let vals: Vec<f32> = (0..16).map(|i| 10.0 + i as f32).collect();
            image.write_data(&vals).unwrap();
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("palikoi-cov-replay-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let tif_path = dir.join("wm.tif");
        std::fs::write(&tif_path, wm_file.get_ref()).unwrap();
        let p1 = dir.join("pack1");
        let p2 = dir.join("pack2");
        let r1 = publish(
            &tif_path,
            &p1,
            "m",
            "WGS84",
            None,
            None,
            Resampling::Nearest,
        )
        .unwrap();
        let r2 = publish(
            &tif_path,
            &p2,
            "m",
            "WGS84",
            None,
            None,
            Resampling::Nearest,
        )
        .unwrap();
        assert_eq!(r1, r2);
        assert_eq!(
            std::fs::read(p1.join("coverage.mlg")).unwrap(),
            std::fs::read(p2.join("coverage.mlg")).unwrap()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
