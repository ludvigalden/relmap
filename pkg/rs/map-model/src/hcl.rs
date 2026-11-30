//! Terraform and OpenTofu files read for their structure: parsed as HCL,
//! never evaluated. Only literal strings are taken; an expression is
//! something Terraform computes, and relmap reads none.

use std::collections::BTreeMap;

use hcl_edit::Span;
use hcl_edit::expr::{Expression, ObjectKey};
use hcl_edit::structure::{Block, Body};

/// A file that does not parse: why, and where (1-based line and column).
pub(crate) struct Unparsable {
    pub(crate) why: String,
    pub(crate) at: (u32, u32),
}

/// The body of a Terraform or OpenTofu file.
pub(crate) fn parse(text: &str) -> Result<Body, Unparsable> {
    hcl_edit::parser::parse_body(text).map_err(|error| {
        let location = error.location();
        Unparsable {
            why: error.message().to_owned(),
            at: (
                u32::try_from(location.line()).unwrap_or(u32::MAX),
                u32::try_from(location.column()).unwrap_or(u32::MAX),
            ),
        }
    })
}

/// One top-level `module "NAME" { … }` block.
pub(crate) struct Module {
    pub(crate) name: String,
    /// The literal source; none when an expression gives it.
    pub(crate) source: Option<String>,
    /// The 1-based line and column of the `source` attribute.
    pub(crate) at: Option<(u32, u32)>,
}

/// Every top-level module block of a body that sets `source`.
pub(crate) fn modules(body: &Body, text: &str) -> Vec<Module> {
    body.get_blocks("module")
        .filter_map(|block| {
            let attribute = block.body.get_attribute("source")?;
            Some(Module {
                name: block
                    .labels
                    .first()
                    .map(|label| label.as_str().to_owned())
                    .unwrap_or_default(),
                source: literal(&attribute.value),
                at: attribute.span().map(|span| position(text, span.start)),
            })
        })
        .collect()
}

/// One binding of a top-level block, by its kind: the first word of a
/// nested block named `<kind>_…binding`, or of the literal `type` of an
/// entry of the block's `bindings` attribute.
pub(crate) struct Binding {
    pub(crate) kind: String,
    /// The block's literal `name`, else its `script_name`.
    pub(crate) caller: Option<String>,
    /// The binding's literal attributes, by name.
    pub(crate) attributes: BTreeMap<String, String>,
}

/// Every binding of each top-level block of a body.
pub(crate) fn bindings(body: &Body) -> Vec<Binding> {
    let mut found = Vec::new();
    for block in body.blocks() {
        let caller = literal_attribute(&block.body, "name")
            .or_else(|| literal_attribute(&block.body, "script_name"));
        for nested in block.body.blocks() {
            let ident = nested.ident.as_str();
            if ident.ends_with("binding") {
                found.push(Binding {
                    kind: first_word(ident),
                    caller: caller.clone(),
                    attributes: block_literals(nested),
                });
            }
        }
        if let Some(attribute) = block.body.get_attribute("bindings") {
            for entry in entries(&attribute.value) {
                let attributes = object_literals(entry);
                if let Some(kind) = attributes.get("type").map(|kind| first_word(kind)) {
                    found.push(Binding {
                        kind,
                        caller: caller.clone(),
                        attributes,
                    });
                }
            }
        }
    }
    found
}

/// The entries of a `bindings` value: a map's values, a list's items.
fn entries(value: &Expression) -> Vec<&Expression> {
    match value {
        Expression::Object(object) => object.iter().map(|(_, value)| value.expr()).collect(),
        Expression::Array(array) => array.iter().collect(),
        _ => Vec::new(),
    }
}

/// The literal string attributes of an object expression, by key.
fn object_literals(value: &Expression) -> BTreeMap<String, String> {
    let Expression::Object(object) = value else {
        return BTreeMap::new();
    };
    object
        .iter()
        .filter_map(|(key, value)| {
            let key = match key {
                ObjectKey::Ident(ident) => ident.as_str().to_owned(),
                ObjectKey::Expression(expression) => literal(expression)?,
            };
            Some((key, literal(value.expr())?))
        })
        .collect()
}

/// The literal string attributes of a block's body, by name.
fn block_literals(block: &Block) -> BTreeMap<String, String> {
    block
        .body
        .attributes()
        .filter_map(|attribute| {
            Some((
                attribute.key.as_str().to_owned(),
                literal(&attribute.value)?,
            ))
        })
        .collect()
}

fn literal_attribute(body: &Body, key: &str) -> Option<String> {
    literal(&body.get_attribute(key)?.value)
}

/// The text of a string with no interpolation; none for anything
/// Terraform would have to compute.
fn literal(value: &Expression) -> Option<String> {
    match value {
        Expression::String(text) => Some(text.as_str().to_owned()),
        Expression::Parenthesis(inner) => literal(inner.inner()),
        _ => None,
    }
}

fn first_word(ident: &str) -> String {
    ident.split('_').next().unwrap_or(ident).to_owned()
}

/// The 1-based line and column of a byte offset.
fn position(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or(before).chars().count() + 1;
    (
        u32::try_from(line).unwrap_or(u32::MAX),
        u32::try_from(column).unwrap_or(u32::MAX),
    )
}
