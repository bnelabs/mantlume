#[derive(Clone)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Raster {
    pub fn new(width: usize, height: usize, color: [u8; 4]) -> Self {
        let mut rgba = vec![0; width * height * 4];
        for pixel in rgba.as_chunks_mut::<4>().0 {
            *pixel = color;
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    pub fn set(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            let start = (y as usize * self.width + x as usize) * 4;
            self.rgba[start..start + 4].copy_from_slice(&rgba);
        }
    }

    pub fn disk(&mut self, x: f64, y: f64, radius: f64, color: [u8; 4]) {
        let radius2 = radius * radius;
        for py in ((y - radius).floor() as i32).max(0)
            ..=((y + radius).ceil() as i32).min(self.height as i32 - 1)
        {
            for px in ((x - radius).floor() as i32).max(0)
                ..=((x + radius).ceil() as i32).min(self.width as i32 - 1)
            {
                if (f64::from(px) - x).powi(2) + (f64::from(py) - y).powi(2) <= radius2 {
                    self.set(px, py, color);
                }
            }
        }
    }

    pub fn line(&mut self, a: (f64, f64), b: (f64, f64), radius: f64, color: [u8; 4]) {
        let steps = ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize).max(1);
        for step in 0..=steps {
            let fraction = step as f64 / steps as f64;
            self.disk(
                a.0 + (b.0 - a.0) * fraction,
                a.1 + (b.1 - a.1) * fraction,
                radius,
                color,
            );
        }
    }
}
