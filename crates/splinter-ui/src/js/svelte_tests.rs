//! The JS host against a real Svelte shell built with the `@splinter-shell/svelte/vite` preset
//! (`tests/svelte`, whose README says how to rebuild it). The other tests use a hand-written
//! fixture that only imitates Svelte's calls.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use blitz_dom::{BaseDocument, NodeId};
use blitz_traits::events::{MouseEventButton, MouseEventButtons, UiEvent, UiEventData};
use keyboard_types::Modifiers;

use super::{Bundle, JsPage, new_document};
use crate::input::{Clock, pointer_event};

const JS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/svelte/bundle.js"
));
const CSS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/svelte/style.css"
));

/// Folders `bundle.js` is built from, and single files, relative to the repository root. Same
/// lists as in `build.ts`.
const SOURCE_DIRS: [&str; 3] = [
    "packages/sdk/src",
    "packages/svelte/src",
    "packages/svelte/test/shell/src",
];
const SOURCE_FILES: [&str; 1] = ["packages/svelte/test/shell/vite.config.ts"];

fn mount() -> JsPage {
    let bundle = Bundle {
        js: JS.into(),
        css: CSS.into(),
    };
    let clock = Rc::new(Clock::Manual(Cell::new(Duration::ZERO)));
    let doc = new_document(400, 200, 1.0, None, None);
    let page = JsPage::new(doc, &bundle, "bar", None, clock).expect("mount");
    page.doc.borrow_mut().resolve_at_frame_time();
    page
}

fn query(page: &JsPage, selector: &str) -> Option<NodeId> {
    page.doc.borrow().query_selector(selector).unwrap()
}

fn find(page: &JsPage, selector: &str) -> NodeId {
    query(page, selector).unwrap_or_else(|| panic!("no {selector}"))
}

fn all(page: &JsPage, selector: &str) -> Vec<String> {
    let doc: std::cell::Ref<BaseDocument> = page.doc.borrow();
    let ids = doc.query_selector_all(selector).unwrap();
    ids.iter()
        .map(|&id| doc.get_node(id).unwrap().text_content())
        .collect()
}

fn text(page: &JsPage, selector: &str) -> String {
    let id = find(page, selector);
    page.doc.borrow().get_node(id).unwrap().text_content()
}

fn click(page: &mut JsPage, selector: &str) {
    let id = find(page, selector);
    let r = page.doc.borrow().get_client_bounding_rect(id).unwrap();
    let at = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let main = MouseEventButton::Main;
    let down = pointer_event(at, main, MouseEventButtons::Primary, Modifiers::empty());
    let up = pointer_event(at, main, MouseEventButtons::None, Modifiers::empty());
    page.handle(UiEvent::untimed(UiEventData::PointerDown(down)));
    page.handle(UiEvent::untimed(UiEventData::PointerUp(up)));
    page.doc.borrow_mut().resolve_at_frame_time();
}

#[test]
fn the_component_mounts_with_its_props_and_scoped_style() {
    let page = mount();
    assert_eq!(text(&page, "button.add"), "0 clicks");
    let app = find(&page, ".app");
    let doc = page.doc.borrow();
    assert_eq!(doc.get_node(app).unwrap().parent, Some(page.body));
    // `surface` reaches the component as a prop and is bound to an attribute.
    let surface = doc.get_node(app).unwrap().attr("data-surface".into());
    assert_eq!(surface, Some("bar"));
    // The compiled `<style>` is applied (the class gets Svelte's scope hash).
    assert_eq!(doc.resolved_style_value(app, "display"), "flex");
    drop(doc);
    assert!(query(&page, ".odd").is_none());
    assert!(all(&page, "li.item").is_empty());
}

#[test]
fn a_click_updates_state_and_the_tree() {
    let mut page = mount();
    click(&mut page, "button.add");
    assert_eq!(text(&page, "button.add"), "1 clicks");
    click(&mut page, "button.add");
    assert_eq!(text(&page, "button.add"), "2 clicks");
}

#[test]
fn if_blocks_open_and_close() {
    let mut page = mount();
    click(&mut page, "button.add");
    assert_eq!(text(&page, ".odd"), "odd");
    click(&mut page, "button.add");
    assert!(query(&page, ".odd").is_none());
    click(&mut page, "button.add");
    assert_eq!(text(&page, ".odd"), "odd");
}

#[test]
fn each_blocks_grow() {
    let mut page = mount();
    for _ in 0..3 {
        click(&mut page, "button.add");
    }
    assert_eq!(all(&page, "li.item"), ["item 1", "item 2", "item 3"]);
}

#[test]
fn each_blocks_remove_and_reorder_keyed_items() {
    let mut page = mount();
    for _ in 0..3 {
        click(&mut page, "button.add");
    }
    click(&mut page, "button.remove");
    assert_eq!(all(&page, "li.item"), ["item 2", "item 3"]);
    click(&mut page, "button.reverse");
    assert_eq!(all(&page, "li.item"), ["item 3", "item 2"]);
    click(&mut page, "button.add");
    assert_eq!(all(&page, "li.item"), ["item 3", "item 2", "item 4"]);
}

/// Emptying an `{#each}` makes Svelte remove its anchor and append it again in the same batch.
#[test]
fn each_blocks_empty_and_refill_without_leaking() {
    let mut page = mount();
    // The first fill makes Svelte build and keep its `<li>` template (an element and a text
    // node, detached), once per page. Later cycles must not add to what is left behind.
    click(&mut page, "button.refill");
    click(&mut page, "button.clear");
    let baseline = page.host.live_nodes();
    for _ in 0..3 {
        click(&mut page, "button.refill");
        assert_eq!(all(&page, "li.item"), ["a", "b"]);
        click(&mut page, "button.clear");
        assert!(all(&page, "li.item").is_empty());
        assert_eq!(page.host.live_nodes(), baseline);
    }
    // Emptied by removing the items one at a time.
    click(&mut page, "button.refill");
    click(&mut page, "button.remove");
    click(&mut page, "button.remove");
    assert!(all(&page, "li.item").is_empty());
    assert_eq!(page.host.live_nodes(), baseline);
    click(&mut page, "button.refill");
    assert_eq!(all(&page, "li.item"), ["a", "b"]);
}

/// Opening and closing blocks must not leave nodes behind on the Rust side.
#[test]
fn toggling_blocks_does_not_leak_nodes() {
    let mut page = mount();
    // Each click adds a list item, so only the `{#if}` block is toggled: two clicks per cycle.
    click(&mut page, "button.add");
    click(&mut page, "button.add");
    let before = page.host.live_nodes();
    for _ in 0..10 {
        click(&mut page, "button.add");
        click(&mut page, "button.add");
    }
    // 20 more items, nothing else: the `{#if}` span came and went ten times.
    assert_eq!(all(&page, "li.item").len(), 22);
    let items = 20;
    // Every item is an `<li>` plus its text node, and Svelte adds no other nodes per item.
    let per_item = (page.host.live_nodes() - before) / items;
    assert!(per_item <= 2, "{per_item} nodes per item");
}

/// `JsPage::new` already refuses a bundle without `dispatch`, `runTimers` and `runFrame`; this
/// covers `busReceive`, which the host doesn't require yet.
#[test]
fn the_bundle_exports_bus_receive() {
    let page = mount();
    page.host
        .call("busReceive", (r#"{"type":"event"}"#,))
        .expect("busReceive");
}

/// `cargo test` reads the committed `bundle.js`. Fail loudly instead of testing old sources.
#[test]
fn svelte_bundle_matches_its_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut paths: Vec<String> = SOURCE_FILES.iter().map(|path| path.to_string()).collect();
    for dir in SOURCE_DIRS {
        walk(&root.join(dir), dir, &mut paths);
    }
    paths.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for path in &paths {
        for byte in std::fs::read(root.join(path)).unwrap() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert!(
        JS.lines()
            .next()
            .unwrap()
            .ends_with(&format!(" {hash:016x}")),
        "tests/svelte/bundle.js is stale: run `bun crates/splinter-ui/tests/svelte/build.ts`"
    );
}

/// Every `.ts` and `.svelte` file under `dir`, as `prefix/…` paths.
fn walk(dir: &PathBuf, prefix: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let path = format!("{prefix}/{name}");
        if entry.file_type().unwrap().is_dir() {
            walk(&entry.path(), &path, out);
        } else if name.ends_with(".ts") || name.ends_with(".svelte") {
            out.push(path);
        }
    }
}
