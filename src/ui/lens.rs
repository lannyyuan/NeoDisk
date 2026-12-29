//! How the tree is looked at: whole, or only what meets the conditions; with
//! colours by position or by type. The charts and the list read sizes and
//! children from here only, so they always agree.

use super::sunburst::View;
use super::theme::{from_hsl, lerp_color, to_hsl, Theme};
use crate::analysis::{Cat, Found, Types};
use crate::i18n::tr;
use crate::tree::{Kind, Tree};
use eframe::egui::Color32;

/// Hue of each type, the same in every theme; the lightness follows it.
const CAT_COLORS: [[u8; 3]; 8] = [
    [0xf2, 0x5f, 0x5c], // video
    [0xff, 0xa9, 0x3f], // image
    [0xf2, 0xd6, 0x4b], // audio
    [0x57, 0xc7, 0x7a], // archive
    [0x2c, 0xc4, 0xb8], // document
    [0x4a, 0xa8, 0xff], // code
    [0x9a, 0x7b, 0xff], // app
    [0xd9, 0x7f, 0xc0], // other
];

pub fn cat_color(theme: &Theme, cat: Cat) -> Color32 {
    let [r, g, b] = CAT_COLORS[cat as usize];
    let c = Color32::from_rgb(r, g, b);
    if theme.dark {
        c
    } else {
        // on paper: a little deeper, to stand out from white
        let (h, s, l) = to_hsl(c);
        from_hsl(h, s * 0.9, l * 0.84)
    }
}

pub fn cat_label(cat: Cat) -> &'static str {
    match cat {
        Cat::Video => tr("Video"),
        Cat::Image => tr("Images"),
        Cat::Audio => tr("Audio"),
        Cat::Archive => tr("Archives"),
        Cat::Document => tr("Documents"),
        Cat::Code => tr("Code and data"),
        Cat::App => tr("Apps and binaries"),
        Cat::Other => tr("Other files"),
    }
}

#[derive(Clone, Copy)]
pub struct Lens<'a> {
    pub t: &'a Tree,
    /// Set while there are conditions and their result is known.
    pub found: Option<&'a Found>,
    /// Show matching items only, at their matching size (else dim the others).
    pub only: bool,
    /// Set when colours stand for types.
    pub types: Option<&'a Types>,
}

impl<'a> Lens<'a> {
    /// The result, if sizes and children follow it.
    pub fn cut(&self) -> Option<&'a Found> {
        self.found.filter(|_| self.only)
    }

    pub fn size(&self, id: u32) -> u64 {
        match self.cut() {
            Some(f) => f.matched(id),
            None => self.t.get(id).size,
        }
    }

    /// Does `id` hold anything that matches? Always, without conditions.
    pub fn lit(&self, id: u32) -> bool {
        self.found.is_none_or(|f| f.matched(id) > 0)
    }

    /// Children, largest first.
    pub fn children(&self, id: u32) -> Vec<u32> {
        match self.cut() {
            None => self.t.sorted_children(id),
            Some(f) => {
                let mut v: Vec<u32> = self.t.children(id).filter(|c| f.matched(*c) > 0).collect();
                v.sort_unstable_by_key(|c| std::cmp::Reverse(f.matched(*c)));
                v
            }
        }
    }

    /// What a view shows, and its total size.
    pub fn view_children(&self, view: View) -> (Vec<u32>, u64) {
        let mut kids = self.children(view.node);
        if view.skip > 0 {
            kids = kids.split_off(view.skip.min(kids.len()));
            let total = kids.iter().map(|k| self.size(*k)).sum();
            (kids, total)
        } else {
            let sum: u64 = kids.iter().map(|k| self.size(*k)).sum();
            (kids, self.size(view.node).max(sum))
        }
    }

    /// Colour of an item at `mid` (0–1) of the wheel, `depth` levels down.
    pub fn color(&self, theme: &Theme, id: u32, mid: f32, depth: usize) -> Color32 {
        let kind = self.t.get(id).kind;
        match kind {
            Kind::Dir | Kind::File => {
                let Some(types) = self.types else { return theme.segment_color(mid, depth, kind == Kind::File) };
                let base = match types.of(id) {
                    Some(c) => cat_color(theme, c),
                    None => theme.neutral,
                };
                // folders a little quieter than the files in them
                if kind == Kind::File { base } else { lerp_color(base, theme.surface, 0.18) }
            }
            Kind::SmallFiles => theme.aggregate_color(),
            Kind::Hidden => lerp_color(theme.neutral, theme.bg_bottom, 0.35),
            Kind::Mount | Kind::Link => theme.text_faint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{classify, find, Spec};
    use crate::ui::sunburst::{layout, Geometry};
    use crate::ui::{theme, treemap};
    use eframe::egui::{Pos2, Rect, Vec2};

    #[test]
    fn dimming_keeps_the_layout_and_cutting_follows_the_matches() {
        let t = crate::scan::synthetic::tree(20_000);
        let types = classify(&t);
        let spec = Spec { text: String::new(), min: 50_000_000, cats: Cat::Video.bit() };
        let found = find(&t, &types, 0, &spec);
        assert!(found.total > 0 && found.total < t.get(0).size);
        let (theme, geo, view) = (theme::by_name("Hazelnut"), Geometry::new(Pos2::ZERO, 300.0, 6), View::node(0));
        let whole = Lens { t: &t, found: None, only: false, types: None };
        let dimmed = Lens { found: Some(&found), ..whole };
        let cut = Lens { only: true, ..dimmed };
        let shape = |l: Lens| layout(l, view, &geo, 6, &theme, 0).iter().map(|s| (s.key, s.a0.to_bits(), s.a1.to_bits(), s.size)).collect::<Vec<_>>();
        assert_eq!(shape(whole), shape(dimmed));
        let segs = layout(cut, view, &geo, 6, &theme, 0);
        assert_eq!(segs[0].size, found.total);
        assert!(segs.iter().skip(1).all(|s| s.size > 0 && s.lit));
        assert!(layout(dimmed, view, &geo, 6, &theme, 0).iter().any(|s| !s.lit));
        // the treemap too
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0));
        assert_eq!(treemap::layout(cut, view, area, 6, &theme, 0)[0].size, found.total);
        assert_eq!(cut.view_children(view).1, found.total);
        assert_eq!(dimmed.view_children(view).1, t.get(0).size);
    }

    #[test]
    fn files_take_the_colour_of_their_type() {
        let t = crate::scan::synthetic::tree(5_000);
        let types = classify(&t);
        let theme = theme::by_name("Paper");
        let l = Lens { t: &t, found: None, only: false, types: Some(&types) };
        let id = t.nodes.iter().position(|n| n.kind == Kind::File && n.name.ends_with(".mov")).unwrap() as u32;
        assert_eq!(l.color(&theme, id, 0.3, 2), cat_color(&theme, Cat::Video));
        let small = t.nodes.iter().position(|n| n.kind == Kind::SmallFiles).unwrap() as u32;
        assert_eq!(l.color(&theme, small, 0.3, 2), theme.aggregate_color());
    }
}
