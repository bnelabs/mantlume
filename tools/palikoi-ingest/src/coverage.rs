//! Read a numeric GeoTIFF coverage using its declared registration and NoData value.

use super::Result;
use palikoi::{CoverageSource, GeographicCoverage};
use std::{io::Cursor, path::Path};
use tiff::{
    ColorType,
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
};

type Raster<'a> = Decoder<Cursor<&'a [u8]>>;

fn geokey(keys: &[u16], name: u16) -> Result<Option<u16>> {
    let [1, 1, _, count, entries @ ..] = keys else {
        return Err("Invalid GeoTIFF key directory header.".into());
    };
    let (entries, rest) = entries.as_chunks::<4>();
    if !rest.is_empty() || usize::from(*count) != entries.len() {
        return Err("GeoTIFF key count differs from the key directory.".into());
    }
    let mut matches = entries.iter().filter(|entry| entry[0] == name);
    match (matches.next(), matches.next()) {
        (None, _) => Ok(None),
        (Some([_, 0, 1, value]), None) => Ok(Some(*value)),
        _ => Err("Use one directly encoded value per GeoTIFF coordinate key.".into()),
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

fn bounds(decoder: &mut Raster<'_>, width: u32, height: u32) -> Result<([f64; 4], &'static str)> {
    let keys = decoder.get_tag_u16_vec(Tag::GeoKeyDirectoryTag)?;
    if geokey(&keys, 1024)? != Some(2) || geokey(&keys, 2048)? != Some(4326) {
        return Err("Request a WCS GeoTIFF in EPSG:4326 geographic coordinates.".into());
    }
    let registration = match geokey(&keys, 1025)?.unwrap_or(1) {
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
    Ok(([west, south, east, north], registration))
}

fn samples(decoder: &mut Raster<'_>, nodata: Option<f64>) -> Result<Vec<f64>> {
    fn integer<T: Into<f64>>(values: Vec<T>) -> Vec<f64> {
        values.into_iter().map(Into::into).collect()
    }
    let mut values = match decoder.read_image()? {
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
        for value in &mut values {
            if *value == nodata {
                *value = f64::NAN;
            }
        }
    }
    Ok(values)
}

fn decode(
    bytes: &[u8],
    units: &str,
    datum: &str,
    quantity: Option<String>,
) -> Result<GeographicCoverage> {
    let mut decoder = Decoder::new(Cursor::new(bytes))?.with_limits(Limits::default());
    let (width, height) = decoder.dimensions()?;
    if width < 2 || height < 2 || u64::from(width) * u64::from(height) > 5_000_000 {
        return Err(
            "Request a WCS region with up to five million cells and at least two cells per axis."
                .into(),
        );
    }
    if !matches!(
        decoder.colortype()?,
        ColorType::Gray(_) | ColorType::Multiband { num_samples: 1, .. }
    ) || decoder
        .find_tag_unsigned::<u16>(Tag::Orientation)?
        .unwrap_or(1)
        != 1
    {
        return Err(
            "Choose a single numeric north-up coverage band in its standard orientation.".into(),
        );
    }
    let (bounds, registration) = bounds(&mut decoder, width, height)?;
    let nodata = decoder
        .find_tag(Tag::GdalNodata)?
        .map(|tag| -> Result<f64> { Ok(tag.into_string()?.trim().parse()?) })
        .transpose()?;
    let samples = samples(&mut decoder, nodata)?;
    Ok(GeographicCoverage {
        width,
        height,
        bounds,
        samples,
        units: units.to_owned(),
        datum: datum.to_owned(),
        quantity,
        source_format: "GeoTIFF".into(),
        pixel_registration: registration.into(),
        algorithm: "geotiff-north-up-float-coverage/v1".into(),
    })
}

pub(super) fn publish(
    path: &Path,
    output: &Path,
    units: &str,
    datum: &str,
    quantity: Option<String>,
) -> Result<String> {
    let source = CoverageSource::open(path)?;
    let grid = decode(source.bytes(), units, datum, quantity)?;
    Ok(source.publish(grid, output)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype::Gray32Float};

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
}
