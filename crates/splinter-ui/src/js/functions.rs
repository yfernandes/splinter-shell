//! The host functions the bundle calls (`packages/sdk/src/dom/host.d.ts`): they turn a
//! renderer's calls into `DocumentMutator` calls and pass timer and frame requests back.

use std::rc::Rc;
use std::time::Duration;

use blitz_dom::{BaseDocument, QualName, node::NodeData, ns};
use rquickjs::{Ctx, Exception, Function};

use super::dom::{
    FRAGMENT_TAG, attr_qual, js_id, live, node_type, qual, set_input_value, transformed_rect,
};
use super::host::HostState;
use crate::merged_shape;

/// Borrow the document for one host call. A failed borrow means JS was entered while the
/// loop held the document, which the design rules out; report it as a JS exception.
fn with_doc<'js, T>(
    ctx: &Ctx<'js>,
    state: &HostState,
    f: impl FnOnce(&mut BaseDocument) -> Result<T, String>,
) -> rquickjs::Result<T> {
    let mut doc = state
        .doc
        .try_borrow_mut()
        .map_err(|_| Exception::throw_message(ctx, "document is busy (re-entrant host call)"))?;
    f(&mut doc).map_err(|msg| Exception::throw_message(ctx, &msg))
}

/// [`with_doc`] for calls that change the tree, so the next `__rect` reruns layout.
fn with_doc_mut<'js, T>(
    ctx: &Ctx<'js>,
    state: &HostState,
    f: impl FnOnce(&mut BaseDocument) -> Result<T, String>,
) -> rquickjs::Result<T> {
    state.stale.set(true);
    with_doc(ctx, state, f)
}

/// Define the host functions and `console` as globals.
pub(super) fn install(ctx: &Ctx<'_>, state: &Rc<HostState>) -> rquickjs::Result<()> {
    let g = ctx.globals();

    macro_rules! host {
        ($name:literal, |$ctx:ident, $s:ident $(, $arg:ident : $ty:ty)*| $body:expr) => {{
            let $s = state.clone();
            g.set(
                $name,
                Function::new(ctx.clone(), move |$ctx: Ctx<'_>, $($arg: $ty),*| $body)?
                    .with_name($name)?,
            )?;
        }};
    }

    host!("__el", |ctx, s, name: String| with_doc(&ctx, &s, |doc| {
        // Renderers pass only the tag name. Both names here are SVG-only.
        let tag = match name.as_str() {
            "svg" | "path" => QualName::new(None, ns!(svg), name.as_str().into()),
            _ => qual(&name),
        };
        let id = doc.mutate().create_element(tag, vec![]);
        if name == merged_shape::TAG {
            s.merged.borrow_mut().add(id);
        }
        Ok(s.created(id))
    }));
    host!("__frag", |ctx, s| with_doc(&ctx, &s, |doc| {
        Ok(s.created(doc.mutate().create_element(qual(FRAGMENT_TAG), vec![])))
    }));
    host!("__text", |ctx, s, data: String| with_doc(&ctx, &s, |doc| {
        Ok(s.created(doc.mutate().create_text_node(&data)))
    }));
    host!("__comment", |ctx, s, data: String| with_doc(
        &ctx,
        &s,
        |doc| { Ok(s.created(doc.mutate().create_comment_node(&data))) }
    ));
    host!("__type", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(node_type(doc, id))
    }));
    host!("__setText", |ctx, s, id: f64, data: String| with_doc_mut(
        &ctx,
        &s,
        |doc| {
            let id = live(doc, id)?;
            doc.mutate().set_node_text(id, &data);
            Ok(())
        }
    ));
    host!("__getText", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(match &doc.get_node(id).unwrap().data {
            NodeData::Text(t) => Some(t.content.clone()),
            NodeData::Comment { contents } => Some(contents.clone()),
            _ => None,
        })
    }));
    host!("__attr", |ctx, s, id: f64, name: String, value: String| {
        with_doc_mut(&ctx, &s, |doc| {
            let id = live(doc, id)?;
            if name == "value" {
                set_input_value(doc, id, &value);
            } else {
                doc.mutate().set_attribute(id, attr_qual(&name), &value);
            }
            Ok(())
        })
    });
    host!("__rmAttr", |ctx, s, id: f64, name: String| with_doc_mut(
        &ctx,
        &s,
        |doc| {
            let id = live(doc, id)?;
            doc.mutate().clear_attribute(id, attr_qual(&name));
            Ok(())
        }
    ));
    host!("__getAttr", |ctx, s, id: f64, name: String| with_doc(
        &ctx,
        &s,
        |doc| {
            let id = live(doc, id)?;
            let node = doc.get_node(id).unwrap();
            Ok(node
                .attr(blitz_dom::LocalName::from(name.as_str()))
                .map(str::to_owned))
        }
    ));
    host!("__insert", |ctx,
                       s,
                       parent: f64,
                       nodes: Vec<f64>,
                       anchor: Option<f64>| {
        with_doc_mut(&ctx, &s, |doc| {
            let parent = live(doc, parent)?;
            let nodes = nodes
                .into_iter()
                .map(|id| live(doc, id))
                .collect::<Result<Vec<_>, _>>()?;
            match anchor {
                Some(anchor) => {
                    let anchor = live(doc, anchor)?;
                    let anchor_parent = doc.get_node(anchor).unwrap().parent;
                    if anchor_parent != Some(parent) {
                        return Err(format!(
                            "anchor {anchor} is not a child of {parent} (parent {anchor_parent:?})"
                        ));
                    }
                    doc.mutate().insert_nodes_before(anchor, &nodes);
                }
                None => doc.mutate().append_children(parent, &nodes),
            }
            Ok(())
        })
    });
    host!("__children", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(doc
            .get_node(id)
            .unwrap()
            .children
            .iter()
            .map(|&c| js_id(c))
            .collect::<Vec<_>>())
    }));
    host!("__remove", |ctx, s, id: f64| with_doc_mut(
        &ctx,
        &s,
        |doc| {
            let id = live(doc, id)?;
            let mut dropped = Vec::new();
            doc.mutate()
                .remove_and_drop_node_with(id, &mut |n| dropped.push(js_id(n)));
            s.live_nodes.set(s.live_nodes.get() - dropped.len() as i64);
            Ok(dropped)
        }
    ));
    host!("__detach", |ctx, s, id: f64| with_doc_mut(
        &ctx,
        &s,
        |doc| {
            let id = live(doc, id)?;
            doc.mutate().remove_node(id);
            Ok(())
        }
    ));
    host!("__parent", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(doc.get_node(id).unwrap().parent.map(js_id))
    }));
    host!("__first", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(doc
            .get_node(id)
            .unwrap()
            .children
            .first()
            .map(|&c| js_id(c)))
    }));
    host!("__last", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(doc.get_node(id).unwrap().children.last().map(|&c| js_id(c)))
    }));
    host!("__next", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        Ok(doc.mutate().next_sibling_id(id).map(js_id))
    }));
    host!("__style", |ctx, s, id: f64, name: String, value: String| {
        with_doc_mut(&ctx, &s, |doc| {
            let id = live(doc, id)?;
            doc.mutate().set_style_property(id, &name, &value);
            Ok(())
        })
    });
    host!("__rmStyle", |ctx, s, id: f64, name: String| {
        with_doc_mut(&ctx, &s, |doc| {
            let id = live(doc, id)?;
            doc.mutate().remove_style_property(id, &name);
            Ok(())
        })
    });
    host!("__rect", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        // Like a browser, answer from up-to-date layout even mid-batch.
        if s.stale.replace(false) {
            doc.resolve_at_frame_time();
        }
        let r = transformed_rect(doc, id).unwrap_or_default();
        Ok(vec![r.x0, r.y0, r.width(), r.height()])
    }));
    host!("__value", |ctx, s, id: f64| with_doc(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        let input = doc.get_node(id).unwrap().element_data();
        Ok(input.and_then(|el| {
            // Before the first layout the input has no editor, only its attribute.
            el.text_input_data()
                .map(|input| input.editor.raw_text().to_owned())
                .or_else(|| {
                    el.attr(blitz_dom::LocalName::from("value"))
                        .map(str::to_owned)
                })
        }))
    }));
    host!("__focus", |ctx, s, id: f64| with_doc_mut(&ctx, &s, |doc| {
        let id = live(doc, id)?;
        doc.set_focus_to(id);
        Ok(())
    }));
    host!("__close", |_ctx, s| {
        s.closed.set(true);
        rquickjs::Result::Ok(())
    });
    host!("__now", |_ctx, s| {
        rquickjs::Result::Ok(s.clock.elapsed().as_secs_f64() * 1000.0)
    });
    host!("__wake", |_ctx, s, deadline: f64| {
        // Negative means never. So do NaN and times too far off for a `Duration`.
        s.wake
            .set(Duration::try_from_secs_f64(deadline / 1000.0).ok());
        rquickjs::Result::Ok(())
    });
    host!("__frame", |_ctx, s, wanted: bool| {
        s.frame_wanted.set(wanted);
        rquickjs::Result::Ok(())
    });
    host!("__flush", |_ctx, s| {
        s.dirty.set(true);
        rquickjs::Result::Ok(())
    });
    host!("__listen", |_ctx, s, ty: String, delta: i32| {
        *s.listening.borrow_mut().entry(ty).or_default() += delta;
        rquickjs::Result::Ok(())
    });
    host!("__busSend", |_ctx, s, json: String| {
        s.bus.send(&json);
        rquickjs::Result::Ok(())
    });
    g.set(
        "__log",
        Function::new(
            ctx.clone(),
            |msg: String| tracing::info!(target: "splinter_ui::js::console", "{msg}"),
        )?
        .with_name("__log")?,
    )?;

    // QuickJS-ng has queueMicrotask but no console; UI libraries warn through it.
    ctx.eval::<(), _>(
        r#"globalThis.console = Object.fromEntries(
            ["log", "info", "warn", "error", "debug"].map((level) => [
                level,
                (...args) => __log(`${level}: ${args.map(String).join(" ")}`),
            ]),
        );"#,
    )?;
    Ok(())
}
