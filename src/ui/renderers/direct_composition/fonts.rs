//! Process-private DirectWrite fonts. Never registers fonts with GDI or Windows.
use std::{io, os::windows::ffi::OsStrExt, path::PathBuf};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{Interface, PCWSTR},
};

#[derive(Default)]
pub(super) struct Resources {
    pub collection: Option<IDWriteFontCollection>,
    pub formats: std::cell::RefCell<super::FormatCache>,
}

impl Resources {
    pub fn configure(&mut self, factory: &IDWriteFactory, files: &[PathBuf]) -> io::Result<()> {
        let collection = load(factory, files)?;
        self.formats.get_mut().clear();
        self.collection = collection;
        Ok(())
    }
}

fn load(factory: &IDWriteFactory, files: &[PathBuf]) -> io::Result<Option<IDWriteFontCollection>> {
    if files.is_empty() {
        return Ok(None);
    }
    let build = || -> windows::core::Result<IDWriteFontCollection> {
        // Factory3 is available on the original Windows 10 release. Enumerate
        // every face (including TTCs) instead of requiring Factory5::AddFontFile.
        let factory3: IDWriteFactory3 = factory.cast()?;
        let builder = unsafe { factory3.CreateFontSetBuilder()? };
        for path in files {
            let full = std::fs::canonicalize(path).map_err(|e| {
                windows::core::Error::new(
                    windows::Win32::Foundation::E_INVALIDARG,
                    format!("{}: {e}", path.display()),
                )
            })?;
            let name: Vec<u16> = full.as_os_str().encode_wide().chain(Some(0)).collect();
            let result = unsafe {
                factory
                    .CreateFontFileReference(PCWSTR(name.as_ptr()), None)
                    .and_then(|file| {
                        let mut supported = windows::core::BOOL::default();
                        let mut file_type = DWRITE_FONT_FILE_TYPE::default();
                        let mut count = 0;
                        file.Analyze(&mut supported, &mut file_type, None, &mut count)?;
                        if !supported.as_bool() || count == 0 {
                            return Err(windows::core::Error::new(
                                windows::Win32::Foundation::E_INVALIDARG,
                                "unsupported or empty font file",
                            ));
                        }
                        for index in 0..count {
                            let face = factory3.CreateFontFaceReference(
                                &file,
                                index,
                                DWRITE_FONT_SIMULATIONS_NONE,
                            )?;
                            builder.AddFontFaceReference2(&face)?;
                        }
                        Ok(())
                    })
            };
            result.map_err(|e| {
                windows::core::Error::new(e.code(), format!("font file {}: {e}", path.display()))
            })?;
        }
        unsafe {
            let set = builder.CreateFontSet()?;
            let collection: IDWriteFontCollection =
                factory3.CreateFontCollectionFromFontSet(&set)?.cast()?;
            if collection.GetFontFamilyCount() == 0 {
                return Err(windows::core::Error::new(
                    windows::Win32::Foundation::E_INVALIDARG,
                    "font_files contains no usable font families",
                ));
            }
            Ok(collection)
        }
    };
    build()
        .map(Some)
        .map_err(|e| io::Error::other(format!("local font collection: {e}")))
}

pub(super) fn contains(
    collection: Option<&IDWriteFontCollection>,
    family: PCWSTR,
) -> windows::core::Result<bool> {
    let Some(collection) = collection else {
        return Ok(false);
    };
    let mut index = 0;
    let mut exists = windows::core::BOOL::default();
    unsafe {
        collection.FindFamilyName(family, &mut index, &mut exists)?;
    }
    Ok(exists.as_bool())
}

#[cfg(test)]
mod tests {
    use super::super::{
        FontFace, TextFlow, create_layout, create_text_format_with_collection, measure_layout,
    };
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use std::{
        ffi::c_void,
        sync::{Arc, Mutex},
    };
    use windows::core::{BOOL, IUnknown, Ref, Result, implement};

    #[implement(IDWriteTextRenderer)]
    struct GlyphFiles(Arc<Mutex<Vec<PathBuf>>>);

    #[allow(non_snake_case)]
    impl IDWritePixelSnapping_Impl for GlyphFiles_Impl {
        fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
            Ok(true.into())
        }
        fn GetCurrentTransform(
            &self,
            _: *const c_void,
            transform: *mut DWRITE_MATRIX,
        ) -> Result<()> {
            unsafe {
                *transform = DWRITE_MATRIX {
                    m11: 1.0,
                    m22: 1.0,
                    ..Default::default()
                };
            }
            Ok(())
        }
        fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
            Ok(1.0)
        }
    }

    #[allow(non_snake_case)]
    impl IDWriteTextRenderer_Impl for GlyphFiles_Impl {
        fn DrawGlyphRun(
            &self,
            _: *const c_void,
            _: f32,
            _: f32,
            _: DWRITE_MEASURING_MODE,
            run: *const DWRITE_GLYPH_RUN,
            _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
            _: Ref<IUnknown>,
        ) -> Result<()> {
            unsafe {
                let run = &*run;
                assert!(run.glyphCount > 0);
                let face = run.fontFace.as_ref().unwrap();
                let mut count = 0;
                face.GetFiles(&mut count, None)?;
                let mut files = vec![None; count as usize];
                face.GetFiles(&mut count, Some(files.as_mut_ptr()))?;
                for file in files.into_iter().flatten() {
                    let mut key = std::ptr::null_mut();
                    let mut size = 0;
                    file.GetReferenceKey(&mut key, &mut size)?;
                    let loader: IDWriteLocalFontFileLoader = file.GetLoader()?.cast()?;
                    let len = loader.GetFilePathLengthFromKey(key, size)?;
                    let mut path = vec![0; len as usize + 1];
                    loader.GetFilePathFromKey(key, size, &mut path)?;
                    self.0
                        .lock()
                        .unwrap()
                        .push(PathBuf::from(std::ffi::OsString::from_wide(
                            &path[..len as usize],
                        )));
                }
            }
            Ok(())
        }
        fn DrawUnderline(
            &self,
            _: *const c_void,
            _: f32,
            _: f32,
            _: *const DWRITE_UNDERLINE,
            _: Ref<IUnknown>,
        ) -> Result<()> {
            Ok(())
        }
        fn DrawStrikethrough(
            &self,
            _: *const c_void,
            _: f32,
            _: f32,
            _: *const DWRITE_STRIKETHROUGH,
            _: Ref<IUnknown>,
        ) -> Result<()> {
            Ok(())
        }
        fn DrawInlineObject(
            &self,
            _: *const c_void,
            _: f32,
            _: f32,
            _: Ref<IDWriteInlineObject>,
            _: BOOL,
            _: BOOL,
            _: Ref<IUnknown>,
        ) -> Result<()> {
            Ok(())
        }
    }

    fn glyph_files(
        factory: &IDWriteFactory,
        format: &IDWriteTextFormat,
        text: &str,
    ) -> Vec<PathBuf> {
        let paths = Arc::new(Mutex::new(Vec::new()));
        let renderer: IDWriteTextRenderer = GlyphFiles(paths.clone()).into();
        let layout =
            create_layout(factory, format, text, TextFlow::default(), (1000., 1000.)).unwrap();
        unsafe {
            layout.Draw(None, &renderer, 0., 0.).unwrap();
        }
        let result = paths.lock().unwrap().clone();
        assert!(!result.is_empty());
        result
            .into_iter()
            .map(|p| std::fs::canonicalize(p).unwrap())
            .collect()
    }

    #[test]
    fn private_font_collection_supplies_real_glyphs_and_reloads_transactionally() {
        // Copy an existing Windows font only into a temporary test directory;
        // no font binary is bundled, downloaded, or installed.
        let source = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/arial.ttf");
        let dir = std::env::temp_dir().join(format!("rime-private-font-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("本地字体.ttf");
        std::fs::copy(&source, &path).unwrap();
        let canonical = std::fs::canonicalize(&path).unwrap();
        {
            let factory: IDWriteFactory =
                unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
            // The compatibility path must retain every face of a collection,
            // not just its first face. Use an installed TTC without bundling it.
            let ttc = source.parent().unwrap().join("cambria.ttc");
            if ttc.exists() {
                let name: Vec<u16> = ttc.as_os_str().encode_wide().chain(Some(0)).collect();
                let mut supported = windows::core::BOOL::default();
                let mut file_type = DWRITE_FONT_FILE_TYPE::default();
                let mut faces = 0;
                unsafe {
                    factory
                        .CreateFontFileReference(PCWSTR(name.as_ptr()), None)
                        .unwrap()
                        .Analyze(&mut supported, &mut file_type, None, &mut faces)
                        .unwrap();
                }
                assert!(supported.as_bool() && faces > 1);
                let collection = load(&factory, &[ttc]).unwrap().unwrap();
                // DirectWrite can add simulated bold/italic entries, so count
                // distinct face indices rather than collection font entries.
                let mut loaded = std::collections::BTreeSet::new();
                unsafe {
                    for index in 0..collection.GetFontFamilyCount() {
                        let family = collection.GetFontFamily(index).unwrap();
                        for font in 0..family.GetFontCount() {
                            loaded.insert(
                                family
                                    .GetFont(font)
                                    .unwrap()
                                    .CreateFontFace()
                                    .unwrap()
                                    .GetIndex(),
                            );
                        }
                    }
                }
                assert_eq!(
                    loaded,
                    (0..faces).collect(),
                    "all TTC faces must enter the private collection"
                );
            } else {
                eprintln!("Cambria TTC unavailable; multi-face collection check skipped");
            }
            let mut resources = Resources::default();
            resources
                .configure(&factory, std::slice::from_ref(&path))
                .unwrap();
            let format_for = |chain: &str, collection: Option<&IDWriteFontCollection>, vertical| {
                let faces = crate::ui::renderers::text::parse_font_faces(chain).unwrap();
                create_text_format_with_collection(&factory, &faces, 24., vertical, collection)
                    .unwrap()
            };
            for chain in [
                "Arial",
                "Missing Rime Test Family, Arial",
                "Arial:30:39, Courier New",
            ] {
                let format = format_for(chain, resources.collection.as_ref(), false);
                assert!(
                    glyph_files(&factory, &format, "1234")
                        .iter()
                        .all(|p| p == &canonical),
                    "{chain}"
                );
                let paths = glyph_files(&factory, &format, "WWWW");
                assert!(
                    paths
                        .iter()
                        .all(|p| (p == &canonical) == !chain.contains(":30:39")),
                    "{chain}"
                );
            }
            // All role fonts and vertical layout share the same collection.
            for vertical in [false, true] {
                let format = format_for("Arial", resources.collection.as_ref(), vertical);
                let flow = TextFlow {
                    vertical,
                    ..Default::default()
                };
                let layout =
                    create_layout(&factory, &format, "Ag123", flow, (1000., 1000.)).unwrap();
                let metrics = measure_layout(layout, flow).unwrap();
                assert!(metrics.extent.0 > 0. && metrics.extent.1 > 0.);
            }
            let local = format_for("Arial", resources.collection.as_ref(), false);
            assert!(
                glyph_files(&factory, &local, "中文😀")
                    .iter()
                    .all(|p| p != &canonical)
            );
            resources.formats.borrow_mut().insert(
                (vec![FontFace::default()], 24_f32.to_bits(), false),
                local.clone(),
            );
            let corrupt = dir.join("invalid.ttf");
            std::fs::write(&corrupt, "not a font").unwrap();
            for invalid in [corrupt.clone(), dir.join("missing.ttf")] {
                let error = resources
                    .configure(&factory, &[path.clone(), invalid.clone()])
                    .unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains(invalid.file_name().unwrap().to_str().unwrap())
                );
                assert_eq!(resources.formats.borrow().len(), 1);
                assert!(
                    glyph_files(&factory, &local, "1234")
                        .iter()
                        .all(|p| p == &canonical)
                );
            }
            // Successful rebuild (including the same file list) clears formats.
            resources
                .configure(&factory, std::slice::from_ref(&path))
                .unwrap();
            assert!(resources.formats.borrow().is_empty());
            resources.configure(&factory, &[]).unwrap();
            assert!(resources.collection.is_none());
            let system = format_for("Arial", resources.collection.as_ref(), false);
            assert!(
                glyph_files(&factory, &system, "1234")
                    .iter()
                    .all(|p| p != &canonical)
            );
            // Retained text layouts/formats still own the old font resources.
            assert!(
                glyph_files(&factory, &local, "1234")
                    .iter()
                    .all(|p| p == &canonical)
            );
            std::fs::remove_file(corrupt).unwrap();
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
