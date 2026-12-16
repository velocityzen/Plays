use crate::{AssetSource, DevicePixels, IsZero, Result, SharedString, Size};
use resvg::tiny_skia::Pixmap;
use std::{
    hash::Hash,
    sync::{Arc, LazyLock},
};

/// When rendering SVGs, we render them at twice the size to get a higher-quality result.
pub const SMOOTH_SVG_SCALE_FACTOR: f32 = 2.;

#[derive(Clone, PartialEq, Hash, Eq)]
pub(crate) struct RenderSvgParams {
    pub(crate) path: SharedString,
    pub(crate) size: Size<DevicePixels>,
}

#[derive(Clone)]
pub struct SvgRenderer {
    asset_source: Arc<dyn AssetSource>,
    usvg_options: Arc<usvg::Options>,
    /// Where text's fonts come from: the system's, loaded once for every
    /// renderer, when text first needs one.
    fonts: Arc<usvg::FontdbResolver>,
}

/// Plays: CSS's generic font families, such as sans-serif, as fontconfig
/// names them here, so that text in them is drawn. fontdb's own are
/// Microsoft's fonts, which few Linux systems have.
#[cfg(all(any(target_os = "linux", target_os = "freebsd"), feature = "font-kit"))]
fn name_generic_families(db: &mut usvg::fontdb::Database) {
    use font_kit::family_name::FamilyName;
    use font_kit::properties::Properties;
    use font_kit::source::SystemSource;

    let source = SystemSource::new();
    let named = |generic| {
        let handle = source
            .select_best_match(&[generic], &Properties::new())
            .ok()?;
        Some(handle.load().ok()?.family_name())
    };
    if let Some(family) = named(FamilyName::Serif) {
        db.set_serif_family(family);
    }
    if let Some(family) = named(FamilyName::SansSerif) {
        db.set_sans_serif_family(family);
    }
    if let Some(family) = named(FamilyName::Monospace) {
        db.set_monospace_family(family);
    }
    if let Some(family) = named(FamilyName::Cursive) {
        db.set_cursive_family(family);
    }
    if let Some(family) = named(FamilyName::Fantasy) {
        db.set_fantasy_family(family);
    }
}

pub enum SvgSize {
    Size(Size<DevicePixels>),
    ScaleFactor(f32),
}

impl SvgRenderer {
    pub fn new(asset_source: Arc<dyn AssetSource>) -> Self {
        static FONT_DB: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            #[cfg(all(any(target_os = "linux", target_os = "freebsd"), feature = "font-kit"))]
            name_generic_families(&mut db);
            Arc::new(db)
        });
        Self {
            asset_source,
            usvg_options: Arc::default(),
            fonts: Arc::new(usvg::FontdbResolver::new(|| FONT_DB.clone())),
        }
    }

    pub(crate) fn render(
        &self,
        params: &RenderSvgParams,
    ) -> Result<Option<(Size<DevicePixels>, Vec<u8>)>> {
        anyhow::ensure!(!params.size.is_zero(), "can't render at a zero size");

        // Load the tree.
        let Some(bytes) = self.asset_source.load(&params.path)? else {
            return Ok(None);
        };

        let pixmap = self.render_pixmap(&bytes, SvgSize::Size(params.size))?;

        // Convert the pixmap's pixels into an alpha mask.
        let size = Size::new(
            DevicePixels(pixmap.width() as i32),
            DevicePixels(pixmap.height() as i32),
        );
        let alpha_mask = pixmap
            .pixels()
            .iter()
            .map(|p| p.alpha())
            .collect::<Vec<_>>();
        Ok(Some((size, alpha_mask)))
    }

    pub fn render_pixmap(&self, bytes: &[u8], size: SvgSize) -> Result<Pixmap, usvg::Error> {
        let resolvers = usvg::Resolvers {
            font: &*self.fonts,
            ..usvg::Resolvers::default()
        };
        let tree = usvg::Tree::from_data(bytes, &self.usvg_options, &resolvers)?;
        let svg_size = tree.size();
        let scale = match size {
            SvgSize::Size(size) => size.width.0 as f32 / svg_size.width(),
            SvgSize::ScaleFactor(scale) => scale,
        };

        // Render the SVG to a pixmap with the specified width and height.
        let mut pixmap = resvg::tiny_skia::Pixmap::new(
            (svg_size.width() * scale) as u32,
            (svg_size.height() * scale) as u32,
        )
        .ok_or(usvg::Error::InvalidSize)?;

        let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);

        resvg::render(&tree, transform, &mut pixmap.as_mut());

        Ok(pixmap)
    }
}

#[cfg(test)]
#[path = "tests/svg_renderer.rs"]
mod tests;
