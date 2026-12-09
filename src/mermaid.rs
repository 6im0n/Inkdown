use std::sync::OnceLock;

use merman::theme::{Appearance, BuiltinPreset};
use resvg::{tiny_skia, usvg};

/// Mermaid source → premultiplied RGBA pixels (width, height, data).
pub fn render_rgba(src: &str, dark: bool, scale: f32) -> Result<(u32, u32, Vec<u8>), String> {
    let appearance = if dark { Appearance::Dark } else { Appearance::Light };
    let renderer = merman::Renderer::builder()
        .fast_defaults()
        .with_theme_preset(BuiltinPreset::Studio, Some(appearance))
        .build()
        .map_err(|e| e.to_string())?;
    let svg = renderer.render_svg(src).map_err(|e| e.to_string())?;
    let resolvers = usvg::Resolvers { font: fonts(), ..Default::default() };
    let tree = usvg::Tree::from_str(svg.svg(), &usvg::Options::default(), &resolvers)
        .map_err(|e| e.to_string())?;
    let size = tree.size().to_int_size().scale_by(scale).ok_or("empty diagram")?;
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("diagram too large")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Ok((size.width(), size.height(), pixmap.take()))
}

fn fonts() -> &'static usvg::FontdbResolver {
    // Loading system fonts costs tens of ms, so share one lazy database.
    static FONTS: OnceLock<usvg::FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(usvg::FontdbResolver::system)
}

#[cfg(test)]
mod tests {
    #[test]
    fn flowchart_renders_with_text_labels() {
        let r = merman::Renderer::builder().fast_defaults().build().unwrap();
        let svg = r.render_svg("flowchart LR\n  A[Hello] --> B[World]").unwrap();
        // resvg ignores <foreignObject>, so labels must be real <text>.
        assert!(!svg.svg().contains("foreignObject"), "labels use foreignObject");
        assert!(svg.svg().contains("Hello"));
        let (w, h, px) = super::render_rgba("flowchart LR\n  A[Hello] --> B[World]", true, 2.0).unwrap();
        assert!(w > 50 && h > 20);
        assert!(px.iter().any(|&b| b != 0));
    }
}
