//! What the SVG backend puts on the page, for the parts a reader can check
//! without a font.

use otofu_drawlist::{
    DrawItem, DrawList, Ink, Line, LineCap, Page, PageSize, Paint, Path, PathCommand, Point,
};
use otofu_font::FontLibrary;

const STAFF_SPACE_MM: f32 = 1.75;

fn one_page(items: Vec<DrawItem>) -> DrawList {
    let mut list = DrawList::new();
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    for item in items {
        page.push(item);
    }
    list.pages.push(page);
    list
}

fn line(ink: Ink) -> DrawItem {
    DrawItem::Line(Line {
        ink,
        from: Point::new(10.0, 20.0),
        to: Point::new(60.0, 20.0),
        thickness: 0.13,
        cap: LineCap::Butt,
    })
}

fn blob(ink: Ink) -> DrawItem {
    let mut path = Path::default();
    path.commands
        .push(PathCommand::MoveTo(Point::new(0.0, 0.0)));
    path.commands
        .push(PathCommand::LineTo(Point::new(1.0, 0.0)));
    path.commands
        .push(PathCommand::LineTo(Point::new(1.0, 1.0)));
    path.commands.push(PathCommand::Close);
    DrawItem::Path {
        ink,
        path,
        paint: Paint::Fill,
    }
}

fn rendered(items: Vec<DrawItem>) -> String {
    otofu_render_svg::render(&one_page(items), &FontLibrary::new())
        .expect("rendering should work")
        .remove(0)
}

#[test]
fn a_stroke_names_the_ink_it_is_drawn_in() {
    let svg = rendered(vec![line(Ink::Black)]);
    assert!(
        svg.contains("stroke=\"#000000\""),
        "a black line should still name its stroke: {svg}"
    );
    let svg = rendered(vec![line(Ink::Rgb { r: 255, g: 0, b: 0 })]);
    assert!(
        svg.contains("stroke=\"#ff0000\""),
        "a red line should be red: {svg}"
    );
}

#[test]
fn a_fill_names_its_ink_only_where_it_is_not_the_default() {
    // Black is what a viewer fills with when nothing says otherwise, so a page
    // of black music stays as plain in the file as it is on paper. The page's
    // own white ground names a colour, so only the path itself is read.
    let svg = rendered(vec![blob(Ink::Black)]);
    let path = svg
        .lines()
        .find(|line| line.starts_with("<path"))
        .unwrap_or_else(|| panic!("no path was drawn: {svg}"));
    assert!(
        !path.contains("fill="),
        "a black fill should name no colour: {path}"
    );
    let svg = rendered(vec![blob(Ink::Rgb { r: 0, g: 128, b: 0 })]);
    assert!(
        svg.contains("fill=\"#008000\""),
        "a green fill should be green: {svg}"
    );
}
