//! The options dialog's layout, and which of what it draws belongs with
//! which of the things in it that are used.
//!
//! Its layout doesn't say: a slider's caption, the plate behind it and the
//! words at its ends are drawn by the panel or the page it's on, and a
//! panel's title is a widget beside the panel. They're told by where they
//! are: each goes with the first thing used that's below where it starts, of
//! those on the panel or page that draws it.

use std::ops::Range;
use std::sync::Arc;

use crate::GameData;
use crate::widgets::{Rect, ViewElement, Widget};

const FILE: &str = "UI/Shared/options_dialog.tgi";
const DIALOG: &str = "OptionsDialog";

/// The kinds of widget that are used to set something.
const USED: [&str; 4] = ["TOGGLE_BUTTON", "SLIDER_ADVANCED", "DROPDOWN", "EDITBOX"];

/// How far to a thing's side something that goes with it can be: less than
/// the space between the pages' columns.
const BESIDE: f32 = 10.0;

/// The options dialog's layout.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionsDialog(pub Widget);

/// Something on a page of the dialog, where it is on the layouts' screen.
pub type Placed<'a, T> = (&'a T, Rect);

/// A page of the dialog, taken apart.
pub struct OptionsPage<'a> {
    /// What's used on it, those the layout hides aside.
    pub used: Vec<Used<'a>>,
    /// What the page and its panels draw, in the order drawn.
    pub drawn: Vec<Drawn<'a>>,
    /// The panels' titles.
    pub titles: Vec<Placed<'a, Widget>>,
    /// How many panels it has, itself included.
    panels: usize,
}

/// Something a page is used for.
#[derive(Clone, Copy)]
pub struct Used<'a> {
    pub widget: &'a Widget,
    pub at: Rect,
    /// Which of the page's panels it's on.
    pub panel: usize,
}

/// Something a page or one of its panels draws.
pub struct Drawn<'a> {
    pub element: &'a ViewElement,
    /// The bounds of what draws it, which it's placed within.
    pub within: Rect,
    /// Which of what's used is on what draws it.
    of: Range<usize>,
}

impl OptionsDialog {
    /// The page that has the widget named `name`.
    pub fn page_with(&self, name: &str) -> Option<OptionsPage<'_>> {
        let page = self.0.children.iter().find(|p| p.find(name).is_some())?;
        let at = page.bounds(self.0.bounds(Rect::SCREEN));
        let mut taken = OptionsPage {
            used: Vec::new(),
            drawn: Vec::new(),
            titles: Vec::new(),
            panels: 0,
        };
        taken.take(page, at);
        Some(taken)
    }

    /// What the dialog calls the panel whose first row has the widget named
    /// `name`.
    pub fn title(&self, name: &str) -> Option<&str> {
        let page = self.page_with(name)?;
        let over = |at: Rect| page.goes_with(at).is_some_and(|w| w.name == name);
        let (title, _) = page.titles.iter().find(|(_, at)| over(*at))?;
        title.label_part()?.text.as_deref()
    }

    /// What the dialog calls what the widget named `name` sets.
    pub fn caption(&self, name: &str) -> Option<&str> {
        let page = self.page_with(name)?;
        let (element, _) = page.caption(name)?;
        element.text.as_deref()
    }
}

impl<'a> OptionsPage<'a> {
    fn take(&mut self, panel: &'a Widget, at: Rect) {
        let on = self.panels;
        self.panels += 1;
        let (first_drawn, first_used) = (self.drawn.len(), self.used.len());
        let drawn = panel.view.iter().flat_map(|v| &v.children);
        self.drawn.extend(drawn.map(|element| Drawn {
            element,
            within: at,
            of: first_used..first_used,
        }));
        let own = first_drawn..self.drawn.len();
        for child in panel.children.iter().filter(|c| c.visible) {
            let child_at = child.bounds(at);
            match child.kind.as_deref() {
                Some("PANEL") => self.take(child, child_at),
                Some("LABEL") => self.titles.push((child, child_at)),
                Some(kind) if USED.contains(&kind) => self.used.push(Used {
                    widget: child,
                    at: child_at,
                    panel: on,
                }),
                _ => {}
            }
        }
        let used = self.used.len();
        for drawn in &mut self.drawn[own] {
            drawn.of.end = used;
        }
    }

    /// The widget of the page that what's at `at` goes with.
    pub fn goes_with(&self, at: Rect) -> Option<&'a Widget> {
        first_below(at, &self.used)
    }

    /// The widget something drawn goes with.
    pub fn drawn_for(&self, drawn: &Drawn<'a>) -> Option<&'a Widget> {
        let at = drawn.element.bounds.place(drawn.within);
        first_below(at, self.beside(drawn))
    }

    /// What's used on the panel or page that draws something.
    pub fn beside(&self, drawn: &Drawn<'a>) -> &[Used<'a>] {
        &self.used[drawn.of.clone()]
    }

    /// What's drawn that goes with the widget named `name`, where it is.
    pub fn around(&self, name: &str) -> impl Iterator<Item = Placed<'a, ViewElement>> {
        (self.drawn.iter())
            .filter(move |d| self.drawn_for(d).is_some_and(|w| w.name == name))
            .map(|d| (d.element, d.element.bounds.place(d.within)))
    }

    /// The words saying what the widget named `name` sets, and where they
    /// are.
    pub fn caption(&self, name: &str) -> Option<Placed<'a, ViewElement>> {
        let says = |e: &ViewElement| e.kind.as_deref() == Some("LABEL") && e.text.is_some();
        let Used { widget, at, .. } = self.used.iter().find(|u| u.widget.name == name)?;
        let own = widget.view.iter().flat_map(|v| &v.children);
        let mut own = own.map(|e| (e, e.bounds.place(*at)));
        own.find(|(e, _)| says(e))
            .or_else(|| self.around(name).find(|(e, _)| says(e)))
    }
}

/// The first of `used` that's below where what's at `at` starts, across
/// from it or right beside it.
fn first_below<'a>(at: Rect, used: &[Used<'a>]) -> Option<&'a Widget> {
    let apart = |used: &Rect| (used.left - at.right).max(at.left - used.right);
    (used.iter())
        .filter(|u| u.at.bottom > at.top && apart(&u.at) <= BESIDE)
        .min_by(|a, b| a.at.top.total_cmp(&b.at.top))
        .map(|u| u.widget)
}

impl GameData {
    /// The options dialog's layout, if there's one.
    pub fn options_dialog(&self) -> Arc<Option<OptionsDialog>> {
        self.kept("options_dialog", || {
            let mut widgets = self.menu_widgets(FILE).into_iter();
            widgets.find(|w| w.name == DIALOG).map(OptionsDialog)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Bounds, Edge, Fields};

    fn widget(name: &str, kind: &str, view: ViewElement, children: Vec<Widget>) -> Widget {
        Widget {
            name: name.into(),
            kind: Some(kind.into()),
            visible: true,
            view: Some(view),
            parts: Vec::new(),
            children,
            videos: Vec::new(),
            fields: Fields(Vec::new()),
        }
    }

    fn over([left, top, wide, high]: [f32; 4]) -> ViewElement {
        ViewElement {
            name: "View".into(),
            kind: Some("GROUP".into()),
            bounds: Bounds {
                left: Edge::Start(left),
                top: Edge::Start(top),
                right: Edge::Past(wide),
                bottom: Edge::Past(high),
            },
            when: Vec::new(),
            texture: None,
            colour: [1.0; 3],
            text: None,
            font: None,
            justify: None,
            tiles: None,
            scenes: Vec::new(),
            children: Vec::new(),
            fields: Fields(Vec::new()),
        }
    }

    fn says(text: &str, at: [f32; 4]) -> ViewElement {
        ViewElement {
            kind: Some("LABEL".into()),
            text: Some(text.into()),
            ..over(at)
        }
    }

    /// A page of two columns: a slider and a dropdown, then a toggle.
    fn dialog() -> OptionsDialog {
        let mut left = over([10.0, 0.0, 300.0, 200.0]);
        left.children = vec![
            says("Speed", [50.0, 20.0, 100.0, 20.0]),
            says("Hotkeys", [10.0, 103.0, 100.0, 20.0]),
            says("Fast", [250.0, 45.0, 50.0, 20.0]),
        ];
        let slider = over([0.0, 40.0, 300.0, 20.0]);
        let dropdown = over([115.0, 100.0, 100.0, 20.0]);
        let left = widget(
            "Left",
            "PANEL",
            left,
            vec![
                widget("Slider", "SLIDER_ADVANCED", slider, Vec::new()),
                widget("Dropdown", "DROPDOWN", dropdown, Vec::new()),
            ],
        );
        let mut toggle = over([0.0, 30.0, 200.0, 20.0]);
        toggle.children = vec![says("Names", [20.0, 0.0, 100.0, 20.0])];
        let right = widget(
            "Right",
            "PANEL",
            over([330.0, 0.0, 300.0, 200.0]),
            vec![widget("Toggle", "TOGGLE_BUTTON", toggle, Vec::new())],
        );
        let title = widget("Title", "LABEL", over([335.0, 0.0, 100.0, 20.0]), vec![]);
        let page = widget(
            "Page",
            "PANEL",
            over([100.0, 100.0, 700.0, 400.0]),
            vec![left, right, title],
        );
        let screen = over([0.0, 0.0, 1024.0, 768.0]);
        OptionsDialog(widget("OptionsDialog", "PANEL", screen, vec![page]))
    }

    #[test]
    fn each_thing_is_called_what_its_beside_it_under_or_on_it() {
        let dialog = dialog();
        assert_eq!(dialog.caption("Slider"), Some("Speed"));
        assert_eq!(dialog.caption("Dropdown"), Some("Hotkeys"));
        assert_eq!(dialog.caption("Toggle"), Some("Names"));
        assert_eq!(dialog.caption("Missing"), None);
    }

    #[test]
    fn whats_drawn_goes_with_the_first_thing_below_where_it_starts() {
        let dialog = dialog();
        let page = dialog.page_with("Slider").unwrap();
        let around =
            |name: &str| -> Vec<_> { page.around(name).map(|(e, _)| e.text.as_deref()).collect() };
        assert_eq!(around("Slider"), [Some("Speed"), Some("Fast")]);
        assert_eq!(around("Dropdown"), [Some("Hotkeys")]);
        let (_, at) = page.titles[0];
        assert_eq!(page.goes_with(at).unwrap().name, "Toggle");
    }
}
