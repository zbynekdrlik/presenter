//! A text pasted from a mail or a document: its bold words come as `##…##`.

use wasm_bindgen::JsCast;

/// Puts the pasted text in the place of the selection and gives the whole field
/// back. `None`: there are no words in it (no HTML, a picture), the browser's own
/// paste does it.
pub fn paste(ev: &web_sys::ClipboardEvent) -> Option<String> {
    let html = ev.clipboard_data()?.get_data("text/html").ok()?;
    let converted = convert_html_bold_to_markers(&html);
    if converted.trim().is_empty() {
        return None;
    }
    ev.prevent_default();

    // The browser puts it in place of the selection: it counts the cursor's
    // place in UTF-16 units, not in the bytes of our text.
    let field = ev.target()?;
    let field = field.dyn_into::<web_sys::HtmlTextAreaElement>().ok()?;
    let (from, to) = (field.selection_start().ok()??, field.selection_end().ok()??);
    field
        .set_range_text_with_start_and_end_and_mode(&converted, from, to, "end")
        .ok()?;
    Some(field.value())
}

/// Convert HTML bold/strong tags to `##...##` markers, strip all other HTML,
/// and normalise whitespace so the result reads like clean plain text.
///
/// Uses a temporary DOM element to parse HTML correctly (handles Gmail's
/// nested spans, style attributes, etc.).
fn convert_html_bold_to_markers(html: &str) -> String {
    let doc = crate::utils::window::document();
    let container = doc.create_element("div").expect("create_element");
    container.set_inner_html(html);

    let mut output = String::new();
    walk_node(&container, &mut output, false);

    // Collapse whitespace per line, remove excessive blank lines
    let mut result = String::new();
    let mut prev_blank = false;
    for line in output.lines() {
        let trimmed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if trimmed.is_empty() {
            if !prev_blank && !result.is_empty() {
                result.push('\n');
            }
            prev_blank = true;
        } else {
            if prev_blank && !result.is_empty() {
                result.push('\n');
            }
            result.push_str(&trimmed);
            result.push('\n');
            prev_blank = false;
        }
    }
    result.trim().to_string()
}

/// Recursively walk DOM nodes, wrapping bold content in ## markers.
fn walk_node(node: &web_sys::Node, output: &mut String, in_bold: bool) {
    use web_sys::Node;
    let node_type = node.node_type();

    if node_type == Node::TEXT_NODE {
        if let Some(text) = node.text_content() {
            output.push_str(&text);
        }
        return;
    }

    if node_type != Node::ELEMENT_NODE {
        return;
    }

    let el: &web_sys::Element = node.unchecked_ref();
    let tag = el.tag_name().to_uppercase();

    // Detect bold: <b>, <strong>, or font-weight bold/700+ via style
    let is_bold_tag = tag == "B" || tag == "STRONG";
    let is_bold_style = el
        .get_attribute("style")
        .map(|s| {
            let s = s.to_lowercase();
            s.contains("font-weight")
                && (s.contains("bold")
                    || s.contains("700")
                    || s.contains("800")
                    || s.contains("900"))
        })
        .unwrap_or(false);
    let this_bold = is_bold_tag || is_bold_style;
    let child_bold = in_bold || this_bold;

    let is_block = matches!(
        tag.as_str(),
        "P" | "DIV" | "BR" | "LI" | "TR" | "H1" | "H2" | "H3" | "H4" | "H5" | "H6" | "BLOCKQUOTE"
    );

    if is_block && !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }

    // Only emit ## at the outermost bold boundary (avoid nested ##)
    let emit_markers = this_bold && !in_bold;
    if emit_markers {
        output.push_str("##");
    }

    let children = node.child_nodes();
    for i in 0..children.length() {
        if let Some(child) = children.item(i) {
            walk_node(&child, output, child_bold);
        }
    }

    if emit_markers {
        output.push_str("##");
    }
    if is_block && !output.ends_with('\n') {
        output.push('\n');
    }
}
