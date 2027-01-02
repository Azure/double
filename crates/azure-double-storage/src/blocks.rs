//! The blocks of a block blob.
//! [Put Block](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block) stages one,
//! and [Put Block List](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list)
//! names the staged and committed blocks that become the blob's content.

use std::collections::HashMap;
use std::sync::Arc;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Bytes, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::wire::{error, explained, invalid_query_value};

/// The longest block ID in bytes, before its base64 encoding.
const ID_LIMIT: usize = 64;
/// The most blocks that one list names.
const LIST_LIMIT: usize = 50_000;

#[derive(Clone)]
pub(super) struct Block {
    id: Arc<[u8]>,
    content: Bytes,
}

impl Block {
    /// The block whose base64 `id` the address names, with `content`.
    pub(super) fn new(id: &str, content: Bytes) -> Result<Self, Response> {
        let Ok(decoded) = STANDARD.decode(id) else {
            return Err(explained(
                invalid_query_value(),
                vec![
                    ("QueryParameterName", "blockid".to_owned()),
                    ("QueryParameterValue", id.to_owned()),
                    ("Reason", "Not a valid base64 string.".to_owned()),
                ],
            ));
        };
        if decoded.len() > ID_LIMIT {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "OutOfRangeInput",
                "One of the request inputs is out of range.",
            ));
        }
        if content.is_empty() {
            return Err(explained(
                error(
                    StatusCode::BAD_REQUEST,
                    "InvalidHeaderValue",
                    "The value for one of the HTTP headers is not in the correct format.",
                ),
                vec![
                    ("HeaderName", "Content-Length".to_owned()),
                    ("HeaderValue", "0".to_owned()),
                ],
            ));
        }
        Ok(Self {
            id: decoded.into(),
            content,
        })
    }
}

/// The blocks in `staged` with `block` added, which replaces a staged block with its ID. Every
/// staged block of a blob has an ID of the same length.
pub(super) fn stage(staged: &[Block], block: &Block) -> Result<Vec<Block>, Response> {
    if staged
        .first()
        .is_some_and(|first| first.id.len() != block.id.len())
    {
        return Err(invalid_block());
    }
    Ok(staged
        .iter()
        .filter(|other| other.id != block.id)
        .chain([block])
        .cloned()
        .collect())
}

/// The decoded block IDs that the `BlockList` in `body` names, or `None` when Azure Double doesn't
/// emulate the list. It reads only `Latest` elements with an ID and no attribute or namespace, as the
/// released clients write them, with nothing but whitespace between them.
pub(super) fn listed(body: &[u8]) -> Option<Result<Vec<Vec<u8>>, Response>> {
    let xml = roxmltree::Document::parse(std::str::from_utf8(body).ok()?).ok()?;
    let root = xml.root_element();
    if !is_plain(root, "BlockList") {
        return None;
    }
    let mut ids = Vec::new();
    for node in root.children() {
        if node.is_text() && node.text().is_some_and(|text| text.trim().is_empty()) {
            continue;
        }
        let text = node
            .first_child()
            .filter(|text| is_plain(node, "Latest") && text.is_text() && !text.has_siblings())?;
        let id = text.text()?;
        let Ok(decoded) = STANDARD.decode(id) else {
            // Azure's position is where the name in the closing tag starts.
            let position = xml.text_pos_at(text.range().end + "</".len());
            return Some(Err(explained(
                error(
                    StatusCode::BAD_REQUEST,
                    "InvalidBlockId",
                    "Block ID is invalid. Block ID must be base64 encoded.",
                ),
                vec![
                    ("InvalidBlockId", id.to_owned()),
                    ("LineNumber", position.row.to_string()),
                    ("LinePosition", position.col.to_string()),
                ],
            )));
        };
        ids.push(decoded);
    }
    (ids.len() <= LIST_LIMIT).then_some(Ok(ids))
}

/// Whether `node` is an element called `name` without a namespace or an attribute.
fn is_plain(node: roxmltree::Node<'_, '_>, name: &str) -> bool {
    node.tag_name() == name.into() && node.attributes().len() == 0
}

/// The content that the blocks named `ids` make, and the blocks as parts of it. A staged block
/// goes before a committed one with its ID. `committed` is `None` for a blob that was uploaded in
/// a single request, and empty when there is no blob.
pub(super) fn commit(
    ids: &[Vec<u8>],
    staged: &[Block],
    committed: Option<&[Block]>,
) -> Result<(Bytes, Vec<Block>), Response> {
    let Some(first) = ids.first() else {
        return Ok((Bytes::new(), Vec::new()));
    };
    if ids.iter().any(|id| id.len() != first.len()) {
        return Err(invalid_list());
    }
    // The staged blocks set the length of the IDs, or the committed ones when none is staged.
    match (staged.first(), committed) {
        (Some(block), _) if block.id.len() != first.len() => return Err(invalid_block()),
        (None, None) => return Err(invalid_block()),
        (None, Some([block, ..])) if block.id.len() != first.len() => return Err(invalid_block()),
        _ => {}
    }
    let blocks: HashMap<&[u8], &Block> = committed
        .unwrap_or_default()
        .iter()
        .chain(staged)
        .map(|block| (&*block.id, block))
        .collect();
    let named = ids
        .iter()
        .map(|id| blocks.get(id.as_slice()).copied())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(invalid_list)?;
    let mut joined = Vec::with_capacity(named.iter().map(|block| block.content.len()).sum());
    for block in &named {
        joined.extend_from_slice(&block.content);
    }
    let content = Bytes::from(joined);
    let mut end = 0;
    let parts = named
        .iter()
        .map(|block| {
            let start = end;
            end += block.content.len();
            Block {
                id: Arc::clone(&block.id),
                content: content.slice(start..end),
            }
        })
        .collect();
    Ok((content, parts))
}

fn invalid_block() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "InvalidBlobOrBlock",
        "The specified blob or block content is invalid.",
    )
}

fn invalid_list() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "InvalidBlockList",
        "The specified block list is invalid.",
    )
}
