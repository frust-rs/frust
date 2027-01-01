//! iOS and macOS: the auxiliary images of a photo file, read with ImageIO.
//!
//! The file's bytes are held in memory (a library asset's original as `apple_metadata` streams
//! it, a file as read here) and ImageIO reads them in place. Each known auxiliary type is asked
//! for on the first image with `CGImageSourceCopyAuxiliaryDataInfoAtIndex`; a type the file does
//! not carry answers nothing and is left out. Samples are copied out as stored.
//!
//! A plane this module cannot return (a pixel format it does not know, a description that does
//! not match its data, a size over a ceiling) is logged, reported with its kind and reason, and
//! skipped, so one odd plane does not hide the others.
//!
//! # Memory
//!
//! The ceilings ([`MAX_PLANE_BYTES`], [`MAX_TOTAL_PLANE_BYTES`]) are checked against the size the
//! description gives, before the samples are copied. The samples ImageIO decoded sit in the
//! `CFData` of the copied info dictionary until then: that dictionary and its autorelease pool are
//! released before the next type is asked for, whether the plane was copied or skipped. What
//! ImageIO itself keeps or allocates to decode a plane is outside these ceilings.
//!
//! The token, when there is one, is checked before a file is read and before each type.
//! ImageIO's own read of a plane cannot be interrupted.

use std::ffi::c_void;
use std::io::Read;
use std::path::Path;
use std::ptr::NonNull;

use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};

use crate::apple_decode::{
    self, Properties, first_image_properties, image_source, no_cache_options, number,
    sub_dictionary,
};
use crate::auxiliary::{
    AuxiliaryFormat, AuxiliaryImage, AuxiliaryImages, AuxiliaryKind, MAX_PLANE_BYTES,
    MAX_TOTAL_PLANE_BYTES, SemanticMatteKind, SkipReason, SkippedAuxiliary,
};
use crate::metadata::MetadataOptions;
use crate::types::PhotoError;

/// The most bytes of one photo file held in memory: 256 MiB, for a file read here and for a
/// library original as `apple_metadata` buffers it. That admits every ordinary original, a 48 MP
/// ProRAW DNG (typically 75 MB or more) and large imported camera RAW files included, while
/// refusing one that has no business being held in memory whole.
pub(crate) const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;

/// The plane byte ceilings of one read; only tests use others than [`CEILINGS`].
#[derive(Clone, Copy)]
struct Ceilings {
    plane: usize,
    total: usize,
}

const CEILINGS: Ceilings = Ceilings {
    plane: MAX_PLANE_BYTES,
    total: MAX_TOTAL_PLANE_BYTES,
};

/// Why [`read_image`] returns no image: the reason reported, and the detail logged.
#[derive(Debug)]
struct Skip {
    reason: SkipReason,
    detail: String,
}

impl Skip {
    fn malformed(detail: impl Into<String>) -> Self {
        Self {
            reason: SkipReason::Malformed,
            detail: detail.into(),
        }
    }
}

// Hand-declared, as in `apple_decode`: the crate enables no `CFData` binding and the workspace
// has no ImageIO bindings. `tests/apple_auxiliary_contract.rs` pins these.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(cf: &CFType) -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFDataGetLength(data: &CFType) -> isize;
    fn CFDataGetBytePtr(data: &CFType) -> *const u8;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCopyAuxiliaryDataInfoAtIndex(
        isrc: &CFType,
        index: usize,
        auxiliary_image_data_type: &CFString,
    ) -> Option<NonNull<CFDictionary>>;
    fn CGImageMetadataGetTypeID() -> usize;
    fn CGImageMetadataCreateXMPData(
        metadata: &CFType,
        options: *const c_void,
    ) -> Option<NonNull<CFType>>;

    static kCGImageAuxiliaryDataInfoData: &'static CFString;
    static kCGImageAuxiliaryDataInfoDataDescription: &'static CFString;
    static kCGImageAuxiliaryDataInfoMetadata: &'static CFString;

    static kCGImageAuxiliaryDataTypeDisparity: &'static CFString;
    static kCGImageAuxiliaryDataTypeDepth: &'static CFString;
    static kCGImageAuxiliaryDataTypePortraitEffectsMatte: &'static CFString;
    static kCGImageAuxiliaryDataTypeSemanticSegmentationHairMatte: &'static CFString;
    static kCGImageAuxiliaryDataTypeSemanticSegmentationSkinMatte: &'static CFString;
    static kCGImageAuxiliaryDataTypeSemanticSegmentationTeethMatte: &'static CFString;
    static kCGImageAuxiliaryDataTypeSemanticSegmentationGlassesMatte: &'static CFString;
    static kCGImageAuxiliaryDataTypeSemanticSegmentationSkyMatte: &'static CFString;
}

/// Every auxiliary type read, with its ImageIO key, in the order the images are returned.
fn auxiliary_types() -> [(AuxiliaryKind, &'static CFString); 8] {
    use AuxiliaryKind::{Depth, Disparity, PortraitMatte, SemanticMatte};
    use SemanticMatteKind::{Glasses, Hair, Skin, Sky, Teeth};
    // SAFETY: reading ImageIO constant keys, valid for the life of the process. All of them
    // exist from iOS 14.1 and macOS 11.0, below what Frust supports.
    unsafe {
        [
            (Disparity, kCGImageAuxiliaryDataTypeDisparity),
            (Depth, kCGImageAuxiliaryDataTypeDepth),
            (PortraitMatte, kCGImageAuxiliaryDataTypePortraitEffectsMatte),
            (
                SemanticMatte(Hair),
                kCGImageAuxiliaryDataTypeSemanticSegmentationHairMatte,
            ),
            (
                SemanticMatte(Skin),
                kCGImageAuxiliaryDataTypeSemanticSegmentationSkinMatte,
            ),
            (
                SemanticMatte(Teeth),
                kCGImageAuxiliaryDataTypeSemanticSegmentationTeethMatte,
            ),
            (
                SemanticMatte(Glasses),
                kCGImageAuxiliaryDataTypeSemanticSegmentationGlassesMatte,
            ),
            (
                SemanticMatte(Sky),
                kCGImageAuxiliaryDataTypeSemanticSegmentationSkyMatte,
            ),
        ]
    }
}

/// The auxiliary images of the file at `path`. Reads the whole file, up to [`MAX_FILE_BYTES`].
/// The caller has refused its UI thread where the platform does.
pub(crate) fn images_in_file(
    path: &Path,
    options: &MetadataOptions,
) -> Result<AuxiliaryImages, PhotoError> {
    if options.is_cancelled() {
        return Err(PhotoError::Cancelled);
    }
    let bytes = read_bounded(path, MAX_FILE_BYTES as u64)?;
    images_from_data(bytes, &|| options.is_cancelled())
}

/// The file's bytes, refusing one longer than `limit`.
fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, PhotoError> {
    let file = std::fs::File::open(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => PhotoError::NotFound,
        _ => error.into(),
    })?;
    let mut bytes = Vec::new();
    // One byte past the limit, to tell a file at it from one over it.
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(PhotoError::InvalidRequest {
            reason: "the file is too large to read",
        });
    }
    Ok(bytes)
}

/// The auxiliary images of the file held in `bytes`; both lists empty when it carries none. Bytes that hold
/// no image ImageIO can read are the decoder's [`PhotoError::Platform`] error.
pub(crate) fn images_from_data(
    bytes: Vec<u8>,
    cancelled: &dyn Fn() -> bool,
) -> Result<AuxiliaryImages, PhotoError> {
    images_within(bytes, cancelled, CEILINGS)
}

/// [`images_from_data`] under `ceilings`.
fn images_within(
    bytes: Vec<u8>,
    cancelled: &dyn Fn() -> bool,
    ceilings: Ceilings,
) -> Result<AuxiliaryImages, PhotoError> {
    apple_decode::with_borrowed_data(bytes, |data| {
        autoreleasepool(|_| images_of(data, cancelled, ceilings))
    })
}

fn images_of(
    data: &CFType,
    cancelled: &dyn Fn() -> bool,
    ceilings: Ceilings,
) -> Result<AuxiliaryImages, PhotoError> {
    let no_cache = no_cache_options();
    let no_cache = no_cache.as_opaque();
    let source = image_source(data, no_cache)?;
    let properties = first_image_properties(&source, no_cache)?;
    let orientation = apple_decode::orientation(&properties);

    let mut found = AuxiliaryImages::default();
    // The sample bytes of the planes returned so far; never over `ceilings.total`.
    let mut total = 0;
    for (kind, key) in auxiliary_types() {
        if cancelled() {
            return Err(PhotoError::Cancelled);
        }
        let max_bytes = ceilings.plane.min(ceilings.total - total);
        // One pool per type, so a plane's buffers are released before the next is asked for.
        let read = autoreleasepool(|_| {
            // SAFETY: `source` is a live image source with an image at index 0 (checked by
            // `first_image_properties`), and `key` is a live string. The Copy-rule result is
            // owned (+1) and released by `CFRetained` on every path.
            let info = unsafe { CGImageSourceCopyAuxiliaryDataInfoAtIndex(&source, 0, key) }
                // SAFETY: a non-null Copy-rule result is owned by the caller, and ImageIO
                // documents it as a dictionary keyed by `CFString`; values stay untyped `CFType`.
                .map(|ptr| unsafe { CFRetained::<Properties>::from_raw(ptr.cast()) });
            info.map(|info| read_image(kind, &info, orientation, max_bytes))
        });
        match read {
            None => {}
            Some(Ok(image)) => {
                total += image.data.len();
                found.images.push(image);
            }
            Some(Err(Skip { reason, detail })) => {
                log::warn!("photo auxiliary image {kind:?} skipped: {detail}");
                found.skipped.push(SkippedAuxiliary { kind, reason });
            }
        }
    }
    if cancelled() {
        return Err(PhotoError::Cancelled);
    }
    Ok(found)
}

/// One plane of at most `max_bytes` from its info dictionary, or why it is skipped.
fn read_image(
    kind: AuxiliaryKind,
    info: &Properties,
    orientation: u8,
    max_bytes: usize,
) -> Result<AuxiliaryImage, Skip> {
    // SAFETY: reading ImageIO constant keys.
    let (data_key, description_key, metadata_key) = unsafe {
        (
            kCGImageAuxiliaryDataInfoData,
            kCGImageAuxiliaryDataInfoDataDescription,
            kCGImageAuxiliaryDataInfoMetadata,
        )
    };
    let description = sub_dictionary(info, description_key)
        .ok_or_else(|| Skip::malformed("no data description"))?;
    // The description's keys have no exported constants; these are their spellings.
    let field = |name: &'static str| {
        number(&description, &CFString::from_static_str(name))
            .filter(|v| v.fract() == 0.0 && *v >= 0.0 && *v <= f64::from(u32::MAX))
            .map(|v| v as u32)
            .ok_or_else(|| Skip::malformed(format!("no usable {name}")))
    };
    let (width, height) = (field("Width")?, field("Height")?);
    let bytes_per_row = field("BytesPerRow")? as usize;
    let code = field("PixelFormat")?;
    let format = AuxiliaryFormat::from_pixel_format(code).ok_or_else(|| Skip {
        reason: SkipReason::UnsupportedFormat,
        detail: format!("unknown pixel format {code:#010x}"),
    })?;

    let len = plane_len(bytes_per_row, height)
        .ok_or_else(|| Skip::malformed("the described size overflows"))?;
    if len > max_bytes {
        return Err(Skip {
            reason: SkipReason::TooLarge,
            detail: format!("{len} bytes, over the {max_bytes} left for it"),
        });
    }
    let value = info
        .get(data_key)
        .ok_or_else(|| Skip::malformed("no data"))?;
    // `None` is also a failed allocation of the copy, reported under the same reason.
    let data = copy_data(&value, len)
        .ok_or_else(|| Skip::malformed("the data does not match its description"))?;

    let metadata_xmp = info.get(metadata_key).and_then(|value| xmp(&value));
    AuxiliaryImage::new(
        kind,
        width,
        height,
        bytes_per_row,
        format,
        data,
        orientation,
        metadata_xmp,
    )
    .ok_or_else(|| Skip::malformed("the description is inconsistent"))
}

/// The byte length of `height` rows of `bytes_per_row`, or `None` when it does not fit a `usize`.
fn plane_len(bytes_per_row: usize, height: u32) -> Option<usize> {
    bytes_per_row.checked_mul(usize::try_from(height).ok()?)
}

/// The first `len` bytes of `value`, when it is a `CFData` holding at least that many.
fn copy_data(value: &CFType, len: usize) -> Option<Vec<u8>> {
    // SAFETY: `value` is a live CF object; both calls only read type identifiers.
    if unsafe { CFGetTypeID(value) != CFDataGetTypeID() } {
        return None;
    }
    // SAFETY: just checked that `value` is a `CFData`.
    let (pointer, available) = unsafe { (CFDataGetBytePtr(value), CFDataGetLength(value)) };
    if pointer.is_null() || usize::try_from(available).ok()? < len {
        return None;
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).ok()?;
    // SAFETY: the data object is alive and not mutated during this call and holds at least `len`
    // bytes at `pointer`; the slice is copied before this function returns.
    bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(pointer, len) });
    Some(bytes)
}

/// `value` serialised as XMP text, when it is image metadata ImageIO can serialise.
fn xmp(value: &CFType) -> Option<String> {
    // SAFETY: `value` is a live CF object; both calls only read type identifiers.
    if unsafe { CFGetTypeID(value) != CGImageMetadataGetTypeID() } {
        return None;
    }
    // SAFETY: just checked that `value` is a `CGImageMetadata`, and null options are allowed.
    // The Create-rule result is owned (+1) and released by `CFRetained`.
    let data = unsafe { CGImageMetadataCreateXMPData(value, std::ptr::null()) }
        // SAFETY: a non-null Create-rule result is owned by the caller.
        .map(|ptr| unsafe { CFRetained::from_raw(ptr) })?;
    // SAFETY: the function returns a `CFData`.
    let len = usize::try_from(unsafe { CFDataGetLength(&data) }).ok()?;
    String::from_utf8(copy_data(&data, len)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apple_test_support::{TempFile, rerun_without_dyld_library_path};
    use objc2_core_foundation::{CFNumber, CFURL};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImage, CGImageAlphaInfo,
        kCGColorSpaceSRGB,
    };

    // Encoding is test-only: the fixtures are written by ImageIO itself, so no binary file
    // lives in the repository.
    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageDestinationCreateWithURL(
            url: &CFURL,
            kind: &CFString,
            count: usize,
            options: Option<&CFDictionary>,
        ) -> Option<NonNull<CFType>>;
        fn CGImageDestinationAddImage(
            idst: &CFType,
            image: &CGImage,
            properties: Option<&CFDictionary>,
        );
        fn CGImageDestinationAddAuxiliaryDataInfo(
            idst: &CFType,
            auxiliary_image_data_type: &CFString,
            info: &CFDictionary,
        );
        fn CGImageDestinationFinalize(idst: &CFType) -> bool;
        fn CGImageMetadataCreateMutable() -> Option<NonNull<CFType>>;
        fn CGImageMetadataSetValueWithPath(
            metadata: &CFType,
            parent: *const c_void,
            path: &CFString,
            value: &CFType,
        ) -> bool;

        static kCGImagePropertyOrientation: &'static CFString;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataCreate(
            allocator: *const c_void,
            bytes: *const u8,
            length: isize,
        ) -> Option<NonNull<CFType>>;
    }

    /// [`images_in_file`] with no token.
    fn read(path: &Path) -> Result<AuxiliaryImages, PhotoError> {
        images_in_file(path, &MetadataOptions::new())
    }

    /// A grey `width x height` main image.
    fn main_image(width: usize, height: usize) -> CFRetained<CGImage> {
        let mut pixels = vec![128u8; width * height * 4];
        // SAFETY: reading Core Graphics' constant colour-space name.
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).expect("space");
        // SAFETY: `pixels` holds `width * 4 * height` bytes and outlives the context, which is
        // dropped at the end of this function after the image has copied the pixels.
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                Some(&space),
                CGImageAlphaInfo::NoneSkipLast.0,
            )
        }
        .expect("bitmap context");
        CGBitmapContextCreateImage(Some(&context)).expect("image")
    }

    /// A plane to embed: its kind, size, row length, pixel format and samples.
    struct Plane {
        kind: AuxiliaryKind,
        width: usize,
        height: usize,
        bytes_per_row: usize,
        format: &'static [u8; 4],
        data: Vec<u8>,
    }

    fn plane(kind: AuxiliaryKind, format: &'static [u8; 4], sample: usize) -> Plane {
        let (width, height) = (32, 24);
        let bytes_per_row = width * sample;
        // Small byte values, so a float plane stays finite.
        let data = (0..bytes_per_row * height)
            .map(|i| (i % 60) as u8)
            .collect();
        Plane {
            kind,
            width,
            height,
            bytes_per_row,
            format,
            data,
        }
    }

    fn info_of(plane: &Plane) -> CFRetained<CFDictionary<CFString, CFType>> {
        let number = |v: i64| CFNumber::new_i64(v);
        let width = number(plane.width as i64);
        let height = number(plane.height as i64);
        let row = number(plane.bytes_per_row as i64);
        let format = number(i64::from(u32::from_be_bytes(*plane.format)));
        let names =
            ["Width", "Height", "BytesPerRow", "PixelFormat"].map(CFString::from_static_str);
        let keys: [&CFString; 4] = [&names[0], &names[1], &names[2], &names[3]];
        let values: [&CFType; 4] = [&width, &height, &row, &format];
        let description = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
        // SAFETY: `CFDataCreate` copies the bytes.
        let data = unsafe {
            CFDataCreate(
                std::ptr::null(),
                plane.data.as_ptr(),
                plane.data.len() as isize,
            )
        }
        // SAFETY: a non-null Create-rule result is owned by the caller.
        .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
        .expect("data");
        // SAFETY: reading ImageIO constant keys.
        let keys: [&CFString; 2] = unsafe {
            [
                kCGImageAuxiliaryDataInfoData,
                kCGImageAuxiliaryDataInfoDataDescription,
            ]
        };
        let values: [&CFType; 2] = [&data, &description];
        CFDictionary::<CFString, CFType>::from_slices(&keys, &values)
    }

    /// Writes a 64 x 48 photo of orientation 6 with `planes` embedded; `false` when this system
    /// cannot encode it.
    fn write_photo(path: &Path, uti: &str, planes: &[Plane]) -> bool {
        let url = CFURL::from_file_path(path).expect("url");
        let uti = CFString::from_str(uti);
        // SAFETY: live CF arguments.
        let Some(dest) = (unsafe { CGImageDestinationCreateWithURL(&url, &uti, 1, None) }) else {
            return false;
        };
        // SAFETY: a non-null Create-rule result is owned by the caller.
        let dest = unsafe { CFRetained::from_raw(dest) };
        let orientation = CFNumber::new_i32(6);
        // SAFETY: reading an ImageIO constant key.
        let keys: [&CFString; 1] = [unsafe { kCGImagePropertyOrientation }];
        let values: [&CFType; 1] = [&orientation];
        let properties = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
        let image = main_image(64, 48);
        // SAFETY: live CF arguments.
        unsafe { CGImageDestinationAddImage(&dest, &image, Some(properties.as_opaque())) };
        for plane in planes {
            let (_, key) = auxiliary_types()
                .into_iter()
                .find(|(kind, _)| *kind == plane.kind)
                .expect("a known kind");
            let info = info_of(plane);
            // SAFETY: live CF arguments, after the image was added.
            unsafe { CGImageDestinationAddAuxiliaryDataInfo(&dest, key, info.as_opaque()) };
        }
        // SAFETY: a live destination.
        unsafe { CGImageDestinationFinalize(&dest) }
    }

    #[test]
    fn an_ordinary_photo_has_no_auxiliary_images() {
        if rerun_without_dyld_library_path!("an_ordinary_photo_has_no_auxiliary_images") {
            return;
        }
        for (uti, ext) in [("public.jpeg", "jpg"), ("public.png", "png")] {
            let file = TempFile::new("ordinary", ext);
            assert!(write_photo(&file.0, uti, &[]), "{uti}");
            assert_eq!(read(&file.0), Ok(AuxiliaryImages::default()), "{uti}");
            assert_eq!(
                crate::PhotoLibrary::auxiliary_images_in_file(&file.0, &MetadataOptions::new()),
                Ok(AuxiliaryImages::default()),
                "{uti}"
            );
        }
    }

    #[test]
    fn an_embedded_disparity_plane_is_read_at_its_stored_size() {
        if rerun_without_dyld_library_path!(
            "an_embedded_disparity_plane_is_read_at_its_stored_size"
        ) {
            return;
        }
        let file = TempFile::new("disparity", "heic");
        let wrote = plane(AuxiliaryKind::Disparity, b"hdis", 2);
        // Every Mac that Frust supports encodes HEIC; failing beats passing without a read.
        assert!(
            write_photo(&file.0, "public.heic", std::slice::from_ref(&wrote)),
            "no HEIC disparity encoder on this host: the round trip did not run"
        );
        let AuxiliaryImages { images, skipped } = read(&file.0).expect("read");
        assert_eq!(skipped, []);
        assert_eq!(images.len(), 1, "{images:?}");
        let image = &images[0];
        assert_eq!(image.kind, AuxiliaryKind::Disparity);
        // The stored size, not the photo's 64 x 48 and not turned by the orientation.
        assert_eq!((image.width, image.height), (32, 24));
        assert_eq!(image.format, AuxiliaryFormat::Float16);
        assert!(image.bytes_per_row >= 64, "{image:?}");
        assert_eq!(image.data.len(), image.bytes_per_row * 24);
        assert_eq!(image.orientation, 6);
        if let Some(xmp) = &image.metadata_xmp {
            assert!(xmp.contains("xmpmeta"), "{xmp}");
        }

        // A cancel stops the read.
        let bytes = std::fs::read(&file.0).unwrap();
        assert_eq!(
            images_from_data(bytes, &|| true),
            Err(PhotoError::Cancelled)
        );
    }

    #[test]
    fn depth_and_matte_planes_are_read_each_as_its_own_kind_and_layout() {
        if rerun_without_dyld_library_path!(
            "depth_and_matte_planes_are_read_each_as_its_own_kind_and_layout",
        ) {
            return;
        }
        let mut ran = 0;
        for (uti, ext) in [("public.heic", "heic"), ("public.jpeg", "jpg")] {
            for (kind, code, format) in [
                (AuxiliaryKind::Depth, b"fdep", AuxiliaryFormat::Float32),
                (
                    AuxiliaryKind::PortraitMatte,
                    b"L008",
                    AuxiliaryFormat::Uint8,
                ),
                (
                    AuxiliaryKind::SemanticMatte(SemanticMatteKind::Hair),
                    b"L008",
                    AuxiliaryFormat::Uint8,
                ),
            ] {
                let file = TempFile::new("planes", ext);
                let wrote = plane(kind, code, format.bytes_per_sample());
                if !write_photo(&file.0, uti, std::slice::from_ref(&wrote)) {
                    eprintln!("SKIPPED {uti} {kind:?}: this host cannot encode it");
                    continue;
                }
                let AuxiliaryImages { images, skipped } = read(&file.0).expect("read");
                assert_eq!(skipped, [], "{uti} {kind:?}");
                assert_eq!(images.len(), 1, "{uti} {kind:?}: {images:?}");
                let image = &images[0];
                assert_eq!(image.kind, kind, "{uti}");
                assert_eq!((image.width, image.height), (32, 24), "{uti} {kind:?}");
                assert_eq!(image.format, format, "{uti} {kind:?}");
                assert_eq!(image.data.len(), image.bytes_per_row * 24);
                ran += 1;
            }
        }
        assert!(
            ran > 0,
            "no depth or matte case could be encoded: nothing was tested"
        );
    }

    #[test]
    fn a_cancelled_token_stops_a_file_call_before_the_read() {
        let token = crate::CancelToken::new();
        token.cancel();
        let options = MetadataOptions::new().cancel(token);
        // Nothing is at the path: a read would answer `NotFound`.
        let missing = TempFile::new("cancelled", "heic");
        assert_eq!(
            images_in_file(&missing.0, &options),
            Err(PhotoError::Cancelled)
        );
        assert_eq!(
            crate::PhotoLibrary::auxiliary_images_in_file(&missing.0, &options),
            Err(PhotoError::Cancelled)
        );
    }

    #[test]
    fn image_metadata_is_serialised_as_xmp_text() {
        // SAFETY: the Create-rule result is owned.
        let metadata = unsafe { CGImageMetadataCreateMutable() }
            // SAFETY: a non-null Create-rule result is owned by the caller.
            .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
            .expect("metadata");
        let path = CFString::from_static_str("xmp:Label");
        let value = CFString::from_static_str("frust-fixture");
        // SAFETY: live CF arguments; a null parent means a top-level tag.
        assert!(unsafe {
            CGImageMetadataSetValueWithPath(&metadata, std::ptr::null(), &path, &value)
        });
        let text = xmp(&metadata).expect("xmp");
        assert!(text.contains("frust-fixture"), "{text}");
    }

    #[test]
    fn a_missing_foreign_or_oversized_file_is_a_typed_error() {
        if rerun_without_dyld_library_path!("a_missing_foreign_or_oversized_file_is_a_typed_error")
        {
            return;
        }
        let missing = TempFile::new("missing", "heic");
        assert_eq!(read(&missing.0), Err(PhotoError::NotFound));

        let text = TempFile::new("text", "jpg");
        std::fs::write(&text.0, b"not an image at all").unwrap();
        assert!(matches!(read(&text.0), Err(PhotoError::Platform(_))));

        assert_eq!(read_bounded(&text.0, 19).map(|b| b.len()), Ok(19));
        assert!(matches!(
            read_bounded(&text.0, 18),
            Err(PhotoError::InvalidRequest { .. })
        ));
    }

    #[test]
    fn only_a_long_enough_data_object_is_copied() {
        // SAFETY: `CFDataCreate` copies the bytes.
        let data = unsafe { CFDataCreate(std::ptr::null(), [1u8, 2, 3].as_ptr(), 3) }
            // SAFETY: a non-null Create-rule result is owned by the caller.
            .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
            .expect("data");
        assert_eq!(copy_data(&data, 2), Some(vec![1, 2]));
        assert_eq!(copy_data(&data, 3), Some(vec![1, 2, 3]));
        assert_eq!(copy_data(&data, 4), None);
        // Not a data object at all.
        assert_eq!(copy_data(&CFNumber::new_i32(1), 1), None);
        assert_eq!(xmp(&data), None);
    }

    fn data_of(bytes: &[u8]) -> CFRetained<CFType> {
        // SAFETY: `CFDataCreate` copies the bytes.
        unsafe { CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize) }
            // SAFETY: a non-null Create-rule result is owned by the caller.
            .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
            .expect("data")
    }

    /// A synthesised description of a 4 x 3 plane of 8-bit samples, with the entry `name` replaced
    /// by `value`, or left out when `value` is `None`. A `name` of `""` changes nothing.
    fn description(
        name: &str,
        value: Option<&CFType>,
    ) -> CFRetained<CFDictionary<CFString, CFType>> {
        let good = [
            ("Width", 4),
            ("Height", 3),
            ("BytesPerRow", 4),
            ("PixelFormat", i64::from(u32::from_be_bytes(*b"L008"))),
        ]
        .map(|(key, v)| (key, CFNumber::new_i64(v)));
        let mut names = Vec::new();
        let mut values: Vec<&CFType> = Vec::new();
        for (key, number) in &good {
            let number: &CFType = number;
            if let Some(entry) = if *key == name { value } else { Some(number) } {
                names.push(CFString::from_static_str(key));
                values.push(entry);
            }
        }
        let keys: Vec<&CFString> = names.iter().map(|name| &**name).collect();
        CFDictionary::<CFString, CFType>::from_slices(&keys, &values)
    }

    /// An info dictionary holding whichever of the two entries it is given.
    fn info_with(
        description: Option<&CFType>,
        data: Option<&CFType>,
    ) -> CFRetained<CFDictionary<CFString, CFType>> {
        // SAFETY: reading ImageIO constant keys.
        let all = unsafe {
            [
                (kCGImageAuxiliaryDataInfoDataDescription, description),
                (kCGImageAuxiliaryDataInfoData, data),
            ]
        };
        let (keys, values): (Vec<&CFString>, Vec<&CFType>) = all
            .into_iter()
            .filter_map(|(key, value)| Some((key, value?)))
            .unzip();
        CFDictionary::<CFString, CFType>::from_slices(&keys, &values)
    }

    /// Why [`read_image`] skips `info` with no ceiling in the way.
    fn skipped_as(info: &Properties) -> SkipReason {
        read_image(AuxiliaryKind::Depth, info, 1, usize::MAX)
            .expect_err("skipped")
            .reason
    }

    #[test]
    fn a_well_formed_synthesised_plane_is_read() {
        let info = info_with(
            Some(description("", None).as_opaque()),
            Some(&data_of(&[7; 12])),
        );
        let image = read_image(AuxiliaryKind::Depth, &info, 3, 12).expect("at the ceiling");
        assert_eq!((image.width, image.height, image.bytes_per_row), (4, 3, 4));
        assert_eq!(image.data, [7; 12]);
        assert_eq!(image.orientation, 3);
    }

    #[test]
    fn a_plane_with_no_usable_description_is_malformed() {
        let data = data_of(&[7; 12]);
        assert_eq!(
            skipped_as(&info_with(None, Some(&data))),
            SkipReason::Malformed,
            "no description"
        );
        assert_eq!(
            skipped_as(&info_with(Some(&data), Some(&data))),
            SkipReason::Malformed,
            "a description that is no dictionary"
        );

        let negative = CFNumber::new_i64(-1);
        let fraction = CFNumber::new_f64(3.5);
        let huge = CFNumber::new_i64(i64::from(u32::MAX) + 1);
        let text = CFString::from_static_str("4");
        let unusable: [(&str, Option<&CFType>); 5] = [
            ("missing", None),
            ("negative", Some(&negative)),
            ("not an integer", Some(&fraction)),
            ("over 32 bits", Some(&huge)),
            ("not a number", Some(&text)),
        ];
        for name in ["Width", "Height", "BytesPerRow", "PixelFormat"] {
            for (what, value) in unusable {
                let info = info_with(Some(description(name, value).as_opaque()), Some(&data));
                assert_eq!(skipped_as(&info), SkipReason::Malformed, "{name} {what}");
            }
        }
    }

    #[test]
    fn an_unknown_pixel_format_is_unsupported() {
        let code = CFNumber::new_i64(i64::from(u32::from_be_bytes(*b"BGRA")));
        let info = info_with(
            Some(description("PixelFormat", Some(&code)).as_opaque()),
            Some(&data_of(&[7; 12])),
        );
        assert_eq!(skipped_as(&info), SkipReason::UnsupportedFormat);
    }

    #[test]
    fn a_plane_whose_data_is_missing_short_or_inconsistent_is_malformed() {
        let good = description("", None);
        let good: &CFType = good.as_opaque();
        assert_eq!(
            skipped_as(&info_with(Some(good), None)),
            SkipReason::Malformed,
            "no data"
        );
        assert_eq!(
            skipped_as(&info_with(Some(good), Some(&data_of(&[7; 11])))),
            SkipReason::Malformed,
            "one byte short of BytesPerRow * Height"
        );
        assert_eq!(
            skipped_as(&info_with(Some(good), Some(&CFNumber::new_i32(12)))),
            SkipReason::Malformed,
            "not a data object"
        );
        let data = data_of(&[7; 12]);
        for (name, value, what) in [
            ("Width", 5, "rows too short for the width"),
            ("Width", 0, "no width"),
            ("Height", 0, "no height"),
        ] {
            let value = CFNumber::new_i64(value);
            let info = info_with(
                Some(description(name, Some(&value)).as_opaque()),
                Some(&data),
            );
            assert_eq!(skipped_as(&info), SkipReason::Malformed, "{what}");
        }
    }

    // A dictionary cannot reach the overflow: each of its two factors is held to 32 bits, so
    // their product fits the 64-bit `usize` of every Apple target. The sizing step is driven
    // directly.
    #[test]
    fn a_size_that_overflows_is_refused() {
        assert_eq!(plane_len(4, 3), Some(12));
        assert_eq!(plane_len(usize::MAX, 2), None);
    }

    #[test]
    fn a_plane_over_its_ceiling_is_too_large_before_its_data_is_copied() {
        let good = description("", None);
        // No data at all: the size alone is refused, before the samples are looked at.
        let info = info_with(Some(good.as_opaque()), None);
        let skip = read_image(AuxiliaryKind::Depth, &info, 1, 11).expect_err("skipped");
        assert_eq!(skip.reason, SkipReason::TooLarge, "{skip:?}");

        // The largest size a description can give.
        let most = CFNumber::new_i64(i64::from(u32::MAX));
        let info = info_with(
            Some(description("BytesPerRow", Some(&most)).as_opaque()),
            None,
        );
        let skip = read_image(AuxiliaryKind::Depth, &info, 1, MAX_PLANE_BYTES).expect_err("over");
        assert_eq!(skip.reason, SkipReason::TooLarge, "{skip:?}");
    }

    #[test]
    fn the_ceilings_are_as_documented() {
        assert_eq!(CEILINGS.plane, 128 << 20);
        assert_eq!(CEILINGS.total, 256 << 20);
    }

    #[test]
    fn a_read_keeps_to_its_plane_and_total_ceilings() {
        if rerun_without_dyld_library_path!("a_read_keeps_to_its_plane_and_total_ceilings") {
            return;
        }
        let file = TempFile::new("ceilings", "heic");
        let planes = [
            plane(AuxiliaryKind::Disparity, b"hdis", 2),
            plane(AuxiliaryKind::Depth, b"fdep", 4),
        ];
        assert!(write_photo(&file.0, "public.heic", &planes), "HEIC");
        let bytes = std::fs::read(&file.0).unwrap();
        let all = read(&file.0).expect("read");
        assert_eq!(all.images.len(), 2, "{all:?}");
        let (first, second) = (all.images[0].data.len(), all.images[1].data.len());
        assert!(first < second, "{first} {second}");

        let within = |plane, total| {
            let found =
                images_within(bytes.clone(), &|| false, Ceilings { plane, total }).expect("read");
            let kinds: Vec<_> = found.images.iter().map(|image| image.kind).collect();
            (kinds, found.skipped)
        };
        let too_large = |kind| SkippedAuxiliary {
            kind,
            reason: SkipReason::TooLarge,
        };
        use AuxiliaryKind::{Depth, Disparity};

        // Both ceilings exactly met.
        assert_eq!(
            within(second, first + second),
            (vec![Disparity, Depth], vec![])
        );
        // One byte under the larger plane's size.
        assert_eq!(
            within(second - 1, usize::MAX),
            (vec![Disparity], vec![too_large(Depth)])
        );
        // Each plane fits, the two together do not.
        assert_eq!(
            within(second, first + second - 1),
            (vec![Disparity], vec![too_large(Depth)])
        );
        // A skipped plane takes nothing from the total.
        assert_eq!(
            within(usize::MAX, first - 1),
            (vec![], vec![too_large(Disparity), too_large(Depth)])
        );
        assert_eq!(
            within(usize::MAX, second),
            (vec![Disparity], vec![too_large(Depth)])
        );
    }

    // ImageIO writes an `L016` plane (16-bit integers) and reads it back as such, which is a layout
    // this crate does not return: a real file with a plane that cannot be read.
    #[test]
    fn an_unreadable_plane_is_reported_beside_the_readable_one() {
        if rerun_without_dyld_library_path!(
            "an_unreadable_plane_is_reported_beside_the_readable_one"
        ) {
            return;
        }
        let unreadable = SkippedAuxiliary {
            kind: AuxiliaryKind::Depth,
            reason: SkipReason::UnsupportedFormat,
        };
        let call = |planes: &[Plane]| {
            let file = TempFile::new("unreadable", "heic");
            assert!(write_photo(&file.0, "public.heic", planes), "HEIC");
            crate::PhotoLibrary::auxiliary_images_in_file(&file.0, &MetadataOptions::new())
                .expect("read")
        };

        let found = call(&[
            plane(AuxiliaryKind::Disparity, b"hdis", 2),
            plane(AuxiliaryKind::Depth, b"L016", 2),
        ]);
        assert_eq!(found.images.len(), 1, "{found:?}");
        assert_eq!(found.images[0].kind, AuxiliaryKind::Disparity);
        assert_eq!(found.skipped, [unreadable]);

        let found = call(&[plane(AuxiliaryKind::Depth, b"L016", 2)]);
        assert_eq!(found.images, []);
        assert_eq!(found.skipped, [unreadable]);
    }
}
