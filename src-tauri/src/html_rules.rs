//! Typst's HTML export has no rules for the elements that only arrange
//! content, and leaves out whatever is inside them. These rules keep the
//! content, without the arrangement, for HTML and Markdown export.

use typst::foundations::{Content, NativeElement, NativeRuleMap, Target};
use typst::layout::{
    AlignElem, BlockBody, BlockElem, ColumnsElem, GridChild, GridElem, GridItem, MoveElem,
    PadElem, PlaceElem, RotateElem, ScaleElem, StackChild, StackElem,
};

pub fn keep_layout_contents(rules: &mut NativeRuleMap) {
    let html = Target::Html;
    rules.register::<AlignElem>(html, |e, _, _| Ok(block(e.body.clone())));
    rules.register::<PadElem>(html, |e, _, _| Ok(block(e.body.clone())));
    rules.register::<PlaceElem>(html, |e, _, _| Ok(block(e.body.clone())));
    rules.register::<ColumnsElem>(html, |e, _, _| Ok(block(e.body.clone())));
    rules.register::<MoveElem>(html, |e, _, _| Ok(block(e.body.clone())));
    rules.register::<RotateElem>(html, |e, _, _| Ok(block(e.body.clone())));
    rules.register::<ScaleElem>(html, |e, _, _| Ok(block(e.body.clone())));
    // Grid cells and stacked items follow one another.
    rules.register::<StackElem>(html, |e, _, _| {
        Ok(Content::sequence(e.children.iter().filter_map(|child| match child {
            StackChild::Block(content) => Some(block(content.clone())),
            StackChild::Spacing(_) => None,
        })))
    });
    rules.register::<GridElem>(html, |e, _, _| {
        let mut cells = Vec::new();
        for child in &e.children {
            match child {
                GridChild::Header(header) => cells.extend(header.children.iter().filter_map(cell)),
                GridChild::Footer(footer) => cells.extend(footer.children.iter().filter_map(cell)),
                GridChild::Item(item) => cells.extend(cell(item)),
            }
        }
        Ok(Content::sequence(cells))
    });
}

fn cell(item: &GridItem) -> Option<Content> {
    match item {
        GridItem::Cell(cell) => Some(block(cell.body.clone())),
        GridItem::HLine(_) | GridItem::VLine(_) => None,
    }
}

fn block(body: Content) -> Content {
    BlockElem::new()
        .with_body(Some(BlockBody::Content(body)))
        .pack()
}
