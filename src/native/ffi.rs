use crate::raster::Raster;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};

pub type Obj = *mut c_void;
pub type Sel = *mut c_void;
pub const NIL: Obj = null_mut();

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            origin: Point { x, y },
            size: Size { width, height },
        }
    }
    pub fn x(self) -> f64 {
        self.origin.x
    }
    pub fn y(self) -> f64 {
        self.origin.y
    }
    pub fn w(self) -> f64 {
        self.size.width
    }
    pub fn h(self) -> f64 {
        self.size.height
    }
    pub fn right(self) -> f64 {
        self.x() + self.w()
    }
    pub fn bottom(self) -> f64 {
        self.y() + self.h()
    }
    pub fn contains(self, p: Point) -> bool {
        self.x() <= p.x && p.x < self.right() && self.y() <= p.y && p.y < self.bottom()
    }
    pub fn inset(self, amount: f64) -> Self {
        Self::new(
            self.x() + amount,
            self.y() + amount,
            self.w() - 2. * amount,
            self.h() - 2. * amount,
        )
    }
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Obj;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    fn objc_msgSend_stret();
    fn objc_allocateClassPair(superclass: Obj, name: *const c_char, extra: usize) -> Obj;
    fn objc_registerClassPair(class: Obj);
    fn class_addMethod(
        class: Obj,
        selector: Sel,
        function: *const (),
        types: *const c_char,
    ) -> bool;
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSFontAttributeName: Obj;
    static NSForegroundColorAttributeName: Obj;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(allocator: Obj, bytes: *const u8, length: isize) -> Obj;
    fn CFRelease(object: Obj);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: Obj, options: Obj) -> Obj;
    fn CGImageSourceCreateImageAtIndex(source: Obj, index: usize, options: Obj) -> Obj;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> Obj;
    fn CGContextRelease(context: Obj);
    fn CGContextSetRGBFillColor(context: Obj, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetRGBStrokeColor(context: Obj, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetLineWidth(context: Obj, width: f64);
    fn CGContextFillRect(context: Obj, rect: Rect);
    fn CGContextClipToRect(context: Obj, rect: Rect);
    fn CGContextFillEllipseInRect(context: Obj, rect: Rect);
    fn CGContextStrokeEllipseInRect(context: Obj, rect: Rect);
    fn CGContextMoveToPoint(context: Obj, x: f64, y: f64);
    fn CGContextAddLineToPoint(context: Obj, x: f64, y: f64);
    fn CGContextBeginPath(context: Obj);
    fn CGContextClosePath(context: Obj);
    fn CGContextEOFillPath(context: Obj);
    fn CGContextStrokePath(context: Obj);
    fn CGContextFillPath(context: Obj);
    fn CGContextAddPath(context: Obj, path: Obj);
    fn CGContextSaveGState(context: Obj);
    fn CGContextRestoreGState(context: Obj);
    fn CGContextTranslateCTM(context: Obj, x: f64, y: f64);
    fn CGContextScaleCTM(context: Obj, x: f64, y: f64);
    fn CGContextSetInterpolationQuality(context: Obj, quality: i32);
    fn CGContextDrawImage(context: Obj, rect: Rect, image: Obj);
    fn CGPathCreateWithRoundedRect(rect: Rect, x: f64, y: f64, transform: *const c_void) -> Obj;
    fn CGDataProviderCreateWithCFData(data: Obj) -> Obj;
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits: usize,
        pixel: usize,
        row: usize,
        space: Obj,
        info: u32,
        provider: Obj,
        decode: *const f64,
        interpolate: bool,
        intent: i32,
    ) -> Obj;
    fn CGImageGetWidth(image: Obj) -> usize;
    fn CGImageGetHeight(image: Obj) -> usize;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        row: usize,
        space: Obj,
        info: u32,
    ) -> Obj;
}

pub fn class(name: &'static CStr) -> Obj {
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn selector(name: &'static str) -> Sel {
    unsafe { sel_registerName(name.as_ptr().cast()) }
}

pub(crate) trait MessageReturn {
    const ENTRY_POINT: unsafe extern "C" fn() = objc_msgSend;
}

macro_rules! ordinary_returns {
    ($($ty:ty),+ $(,)?) => {
        $(impl MessageReturn for $ty {})+
    };
}

// Point and Size are returned in registers on both architectures. Intel's
// objc_msgSend_fpret is only for long double, so CGFloat (f64) uses objc_msgSend.
ordinary_returns!(
    (),
    Obj,
    *const c_char,
    *const u8,
    bool,
    i8,
    isize,
    usize,
    f64,
    Point,
    Size
);

impl MessageReturn for Rect {
    // An Intel NSRect is returned indirectly. The C ABI of the typed
    // function pointer supplies the hidden result pointer to this entry point.
    #[cfg(target_arch = "x86_64")]
    const ENTRY_POINT: unsafe extern "C" fn() = objc_msgSend_stret;
}

macro_rules! send {
    ($object:expr, $selector:literal => $result:ty $(, $argument:expr => $ty:ty)* $(,)?) => {{
        let implementation: unsafe extern "C" fn($crate::native::ffi::Obj, $crate::native::ffi::Sel $(, $ty)*) -> $result =
            std::mem::transmute(<$result as $crate::native::ffi::MessageReturn>::ENTRY_POINT);
        implementation($object, $crate::native::ffi::selector(concat!($selector, "\0")) $(, $argument)*)
    }};
}
pub(crate) use send;

pub fn register(
    name: &'static CStr,
    parent: Obj,
    methods: &[(Sel, *const (), &'static CStr)],
) -> Obj {
    // Window controllers can be rebuilt while AppKit keeps their classes registered.
    let registered = class(name);
    if !registered.is_null() {
        return registered;
    }
    unsafe {
        let subclass = objc_allocateClassPair(parent, name.as_ptr(), 0);
        assert!(!subclass.is_null(), "Objective-C class allocation failed");
        for &(selector, callback, types) in methods {
            assert!(class_addMethod(
                subclass,
                selector,
                callback,
                types.as_ptr()
            ));
        }
        objc_registerClassPair(subclass);
        subclass
    }
}

#[cfg(test)]
#[test]
fn rebuilding_an_appkit_controller_reuses_its_registered_class() {
    let name = c"PalikoiRepeatedRegistrationControl";
    let parent = class(c"NSObject");
    let initial = register(name, parent, &[]);
    assert!(!initial.is_null());
    assert_eq!(register(name, parent, &[]), initial);
}

pub fn string(value: &str) -> Obj {
    let Ok(safe) = CString::new(value).or_else(|_| CString::new(value.replace('\0', "�"))) else {
        return NIL;
    };
    unsafe {
        send!(class(c"NSString"), "stringWithUTF8String:" => Obj, safe.as_ptr() => *const c_char)
    }
}

pub fn rust_string(value: Obj) -> String {
    if value.is_null() {
        return String::new();
    }
    unsafe {
        let pointer = send!(value, "UTF8String" => *const c_char);
        if pointer.is_null() {
            String::new()
        } else {
            CStr::from_ptr(pointer).to_string_lossy().into_owned()
        }
    }
}

pub fn allocation(class: Obj) -> Obj {
    unsafe { send!(class, "alloc" => Obj) }
}

pub fn release(value: Obj) {
    unsafe {
        send!(value, "release" => ());
    }
}

pub struct Pool(Obj);
impl Pool {
    pub fn new() -> Self {
        unsafe { Self(send!(allocation(class(c"NSAutoreleasePool")), "init" => Obj)) }
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        unsafe {
            send!(self.0, "drain" => ());
        }
    }
}

fn native_color(color: Color) -> Obj {
    let [r, g, b, a] = color.floats();
    unsafe {
        send!(class(c"NSColor"), "colorWithSRGBRed:green:blue:alpha:" => Obj, r => f64, g => f64, b => f64, a => f64)
    }
}

pub fn font(size: f64, weight: f64) -> Obj {
    unsafe {
        send!(class(c"NSFont"), "systemFontOfSize:weight:" => Obj, size => f64, weight => f64)
    }
}

#[derive(Clone, Copy)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);
impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(r, g, b, 255)
    }
    fn floats(self) -> [f64; 4] {
        [self.0, self.1, self.2, self.3].map(|byte| f64::from(byte) / 255.)
    }
}

pub struct Painter(Obj);

impl Painter {
    pub fn current() -> Self {
        unsafe {
            let graphics = send!(class(c"NSGraphicsContext"), "currentContext" => Obj);
            Self(send!(graphics, "CGContext" => Obj))
        }
    }

    fn fill_color(&self, color: Color) {
        let [r, g, b, a] = color.floats();
        unsafe { CGContextSetRGBFillColor(self.0, r, g, b, a) }
    }

    fn stroke_color(&self, color: Color, width: f64) {
        let [r, g, b, a] = color.floats();
        unsafe {
            CGContextSetRGBStrokeColor(self.0, r, g, b, a);
            CGContextSetLineWidth(self.0, width);
        }
    }

    pub fn fill(&self, rect: Rect, color: Color) {
        self.fill_color(color);
        unsafe {
            CGContextFillRect(self.0, rect);
        }
    }

    pub fn rounded(&self, rect: Rect, radius: f64, fill: Color, outline: Option<Color>) {
        unsafe {
            let path = CGPathCreateWithRoundedRect(rect, radius, radius, null());
            self.fill_color(fill);
            CGContextBeginPath(self.0);
            CGContextAddPath(self.0, path);
            CGContextFillPath(self.0);
            if let Some(outline) = outline {
                self.stroke_color(outline, 1.);
                CGContextBeginPath(self.0);
                CGContextAddPath(self.0, path);
                CGContextStrokePath(self.0);
            }
            CFRelease(path);
        }
    }

    pub fn line(&self, a: Point, b: Point, color: Color, width: f64) {
        self.stroke_color(color, width);
        unsafe {
            CGContextBeginPath(self.0);
            CGContextMoveToPoint(self.0, a.x, a.y);
            CGContextAddLineToPoint(self.0, b.x, b.y);
            CGContextStrokePath(self.0);
        }
    }

    pub fn path(&self, points: impl IntoIterator<Item = Option<Point>>, color: Color, width: f64) {
        self.stroke_color(color, width);
        unsafe {
            CGContextBeginPath(self.0);
            let mut visible = false;
            for p in points {
                match p {
                    Some(point) if visible => CGContextAddLineToPoint(self.0, point.x, point.y),
                    Some(point) => {
                        CGContextMoveToPoint(self.0, point.x, point.y);
                        visible = true;
                    }
                    None => visible = false,
                }
            }
            CGContextStrokePath(self.0);
        }
    }

    pub fn fill_rings(&self, rings: &[Vec<Point>], color: Color) {
        self.fill_color(color);
        unsafe {
            CGContextBeginPath(self.0);
            for ring in rings {
                if let Some((first, rest)) = ring.split_first() {
                    CGContextMoveToPoint(self.0, first.x, first.y);
                    for point in rest {
                        CGContextAddLineToPoint(self.0, point.x, point.y);
                    }
                    CGContextClosePath(self.0);
                }
            }
            CGContextEOFillPath(self.0);
        }
    }

    pub fn circle(&self, at: Point, radius: f64, color: Color, stroke: Option<Color>) {
        let rect = Rect::new(at.x - radius, at.y - radius, radius * 2., radius * 2.);
        self.fill_color(color);
        unsafe { CGContextFillEllipseInRect(self.0, rect) }
        if let Some(stroke) = stroke {
            self.stroke_color(stroke, 1.);
            unsafe { CGContextStrokeEllipseInRect(self.0, rect) }
        }
    }

    pub fn clip(&self, rect: Rect, draw: impl FnOnce()) {
        unsafe {
            CGContextSaveGState(self.0);
            CGContextClipToRect(self.0, rect);
            draw();
            CGContextRestoreGState(self.0);
        }
    }

    fn text_attributes(size: f64, weight: f64, color: Color) -> Obj {
        unsafe {
            let attributes = send!(class(c"NSMutableDictionary"), "dictionary" => Obj);
            send!(attributes, "setObject:forKey:" => (), font(size, weight) => Obj, NSFontAttributeName => Obj);
            send!(attributes, "setObject:forKey:" => (), native_color(color) => Obj, NSForegroundColorAttributeName => Obj);
            attributes
        }
    }

    pub fn title(&self, value: &str, x: f64, y: f64, size: f64, weight: f64, color: Color) {
        unsafe {
            send!(string(value), "drawAtPoint:withAttributes:" => (), Point {x,y} => Point, Self::text_attributes(size,weight,color) => Obj);
        }
    }

    pub fn centered(&self, value: &str, rect: Rect, size: f64, weight: f64, color: Color) {
        unsafe {
            let attrs = Self::text_attributes(size, weight, color);
            let text = string(value);
            let width = send!(text, "sizeWithAttributes:" => Size, attrs => Obj).width;
            send!(text, "drawAtPoint:withAttributes:" => (),
                Point { x: rect.x() + (rect.w() - width) * 0.5, y: rect.y() + (rect.h() - size * 1.2) * 0.5 } => Point,
                attrs => Obj);
        }
    }

    pub fn wrap(&self, value: &str, rect: Rect, size: f64, weight: f64, color: Color) {
        unsafe {
            send!(string(value), "drawInRect:withAttributes:" => (), rect => Rect, Self::text_attributes(size, weight, color) => Obj);
        }
    }

    pub fn raster(&self, image: &Raster, rect: Rect) {
        unsafe {
            let bytes = CFDataCreate(NIL, image.rgba.as_ptr(), image.rgba.len() as isize);
            let provider = CGDataProviderCreateWithCFData(bytes);
            let color = CGColorSpaceCreateDeviceRGB();
            let bitmap = CGImageCreate(
                image.width,
                image.height,
                8,
                32,
                image.width * 4,
                color,
                3,
                provider,
                null(),
                true,
                0,
            );
            if !bitmap.is_null() {
                CGContextSaveGState(self.0);
                CGContextTranslateCTM(self.0, rect.x(), rect.bottom());
                CGContextScaleCTM(self.0, 1., -1.);
                CGContextSetInterpolationQuality(self.0, 3);
                CGContextDrawImage(self.0, Rect::new(0., 0., rect.w(), rect.h()), bitmap);
                CGContextRestoreGState(self.0);
                CFRelease(bitmap);
            }
            CFRelease(color);
            CFRelease(provider);
            CFRelease(bytes);
        }
    }
}

pub fn decode(data: &[u8]) -> Result<Raster, String> {
    unsafe {
        let bytes = CFDataCreate(NIL, data.as_ptr(), data.len() as isize);
        let source = CGImageSourceCreateWithData(bytes, NIL);
        CFRelease(bytes);
        if source.is_null() {
            return Err("ImageIO could not read the atlas texture.".into());
        }
        let image = CGImageSourceCreateImageAtIndex(source, 0, NIL);
        CFRelease(source);
        if image.is_null() {
            return Err("ImageIO did not decode an atlas image.".into());
        }
        let width = CGImageGetWidth(image);
        let height = CGImageGetHeight(image);
        if width == 0 || height == 0 || width.saturating_mul(height) > 25_000_000 {
            CFRelease(image);
            return Err("Use textures up to 25 million pixels.".into());
        }
        let mut raster = Raster::new(width, height, [0, 0, 0, 0]);
        let color = CGColorSpaceCreateDeviceRGB();
        let context = CGBitmapContextCreate(
            raster.rgba.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            color,
            1,
        );
        CFRelease(color);
        if context.is_null() {
            CFRelease(image);
            return Err("CoreGraphics could not allocate a texture context.".into());
        }
        CGContextDrawImage(
            context,
            Rect::new(0., 0., width as f64, height as f64),
            image,
        );
        CGContextRelease(context);
        CFRelease(image);
        Ok(raster)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appkit_message_return_abis() {
        let _pool = Pool::new();
        let expected = Rect::new(12.5, -6.25, 480., 320.);
        unsafe {
            let boxed = send!(class(c"NSValue"), "valueWithRect:" => Obj, expected => Rect);
            assert!(!boxed.is_null());
            let actual = send!(boxed, "rectValue" => Rect);
            assert_eq!(
                [actual.x(), actual.y(), actual.w(), actual.h()],
                [expected.x(), expected.y(), expected.w(), expected.h()]
            );

            let number = send!(class(c"NSNumber"), "numberWithDouble:" => Obj, -12.5 => f64);
            assert!(!number.is_null());
            assert_eq!(send!(number, "doubleValue" => f64), -12.5);
        }
    }
}
