// SPDX-License-Identifier: GPL-3.0-or-later

//! One sorted tree with all records.
//!
//! A save never changes a node in place. It makes new nodes for the changed
//! records, and for each node above them, up to a new root.

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;

use crate::blocks::{Blocks, Pointer};
use crate::bytes::{Fields, put_u16, put_u64};
use crate::disk::{BLOCK_SIZE, Disk};
use crate::draft::{Draft, padded};
use crate::error::{Error, Result};

const MAGIC: u16 = 0x5154;
/// The bytes of a node before its first item.
const NODE_START: usize = 16;
/// The two sizes in front of each item.
const ITEM_START: usize = 4;
/// The most nodes in memory: 16 MiB of blocks.
const NODES_IN_MEMORY: usize = 4096;
/// The most levels of a tree. A real tree has fewer than 10, also on the largest
/// disk. A longer way means that the record is damaged.
const MOST_LEVELS: usize = 64;

pub(crate) type Key = Vec<u8>;
pub(crate) type Value = Vec<u8>;

/// The records that a save changes. `None` removes a record.
pub(crate) type Updates = BTreeMap<Key, Option<Value>>;

/// One node. The items are in the order of their keys.
#[derive(Debug)]
enum Node {
    Records(Vec<(Key, Value)>),
    /// The key of a pointer is the first key in the node that it goes to.
    Pointers(Vec<(Key, Pointer)>),
}

#[derive(Debug)]
pub(crate) struct Tree {
    root: Pointer,
    /// Bytes that a node can use.
    node_size: usize,
    /// Nodes of the last save, by the number of their block.
    memory: BTreeMap<u64, Rc<Node>>,
}

impl Node {
    /// Reads a node. An item with more than `largest` bytes is not permitted,
    /// because a save could not divide the node.
    fn from_block(data: &[u8], largest: usize) -> Option<Self> {
        let mut fields = Fields::new(data);
        if fields.u16()? != MAGIC {
            return None;
        }
        let has_pointers = match fields.u8()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        fields.u8()?;
        let count = fields.u16()?;
        fields.u16()?;
        fields.u64()?;
        let mut item = || {
            let (key, value) = (usize::from(fields.u16()?), usize::from(fields.u16()?));
            if key.saturating_add(value) > largest {
                return None;
            }
            Some((fields.bytes(key)?.to_vec(), fields.bytes(value)?))
        };
        if has_pointers {
            let pointers = (0..count).map(|_| {
                let (key, value) = item()?;
                Some((key, Pointer::get(&mut Fields::new(value))?))
            });
            let pointers: Vec<_> = pointers.collect::<Option<_>>()?;
            pointers
                .is_sorted_by(|(a, _), (b, _)| a < b)
                .then_some(Self::Pointers(pointers))
        } else {
            let records = (0..count).map(|_| item().map(|(key, value)| (key, value.to_vec())));
            let records: Vec<_> = records.collect::<Option<_>>()?;
            records
                .is_sorted_by(|(a, _), (b, _)| a < b)
                .then_some(Self::Records(records))
        }
    }

    fn first_key(&self) -> Option<&Key> {
        match self {
            Self::Records(records) => records.first().map(|(key, _)| key),
            Self::Pointers(pointers) => pointers.first().map(|(key, _)| key),
        }
    }

    fn to_block(&self) -> Vec<u8> {
        let mut items = Vec::with_capacity(BLOCK_SIZE);
        let mut put = |key: &[u8], value: &[u8]| {
            // An item fits in a node, so its sizes always fit in two bytes.
            put_u16(&mut items, u16::try_from(key.len()).unwrap_or(0));
            put_u16(&mut items, u16::try_from(value.len()).unwrap_or(0));
            items.extend_from_slice(key);
            items.extend_from_slice(value);
        };
        let (kind, count) = match self {
            Self::Records(records) => {
                for (key, value) in records {
                    put(key, value);
                }
                (0, records.len())
            }
            Self::Pointers(pointers) => {
                for (key, pointer) in pointers {
                    let mut value = Vec::with_capacity(Pointer::SIZE);
                    pointer.put(&mut value);
                    put(key, &value);
                }
                (1, pointers.len())
            }
        };
        let mut data = Vec::with_capacity(BLOCK_SIZE);
        put_u16(&mut data, MAGIC);
        data.extend_from_slice(&[kind, 0]);
        put_u16(&mut data, u16::try_from(count).unwrap_or(0));
        let used = NODE_START.saturating_add(items.len());
        put_u16(&mut data, u16::try_from(used).unwrap_or(0));
        put_u64(&mut data, 0);
        data.append(&mut items);
        padded(data)
    }
}

/// Returns the place of the child that can have `key`.
fn child_for(children: &[(Key, Pointer)], key: &[u8]) -> usize {
    children
        .partition_point(|(first, _)| first.as_slice() <= key)
        .saturating_sub(1)
}

impl Tree {
    /// Returns the tree of a store. It reads nothing.
    pub(crate) fn open(root: Pointer, node_size: u32) -> Self {
        Self {
            root,
            node_size: usize::try_from(node_size).unwrap_or(BLOCK_SIZE),
            memory: BTreeMap::new(),
        }
    }

    /// Writes a tree without records, and returns its root.
    pub(crate) fn create<D: Disk>(draft: &mut Draft<'_, '_, D>) -> Result<Pointer> {
        draft.add_node(Node::Records(Vec::new()).to_block())
    }

    /// Returns the largest size of a key with its value. Three items always fit in
    /// a node.
    fn largest_item(&self) -> usize {
        (self.space() / 3).saturating_sub(ITEM_START)
    }

    /// Returns a node. `depth` is the number of nodes above it.
    fn load<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        pointer: Pointer,
        depth: usize,
    ) -> Result<Rc<Node>> {
        if depth >= MOST_LEVELS {
            return Err(blocks.damaged());
        }
        if let Some(node) = self.memory.get(&pointer.block) {
            return Ok(Rc::clone(node));
        }
        let data = blocks.read_record(pointer)?;
        let node = Node::from_block(&data, self.largest_item());
        let node = Rc::new(node.ok_or_else(|| blocks.damaged())?);
        if self.memory.len() >= NODES_IN_MEMORY {
            self.memory.clear();
        }
        self.memory.insert(pointer.block, Rc::clone(&node));
        Ok(node)
    }

    /// Returns the node of an item in a node with pointers. The key of the item is
    /// the first key of the node. Thus no two items can go to the same node.
    fn load_child<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        (key, pointer): &(Key, Pointer),
        depth: usize,
    ) -> Result<Rc<Node>> {
        let node = self.load(blocks, *pointer, depth)?;
        if node.first_key() == Some(key) {
            Ok(node)
        } else {
            Err(blocks.damaged())
        }
    }

    /// Returns the value of a key.
    pub(crate) fn get<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        key: &[u8],
    ) -> Result<Option<Value>> {
        let mut node = self.load(blocks, self.root, 0)?;
        for depth in 1.. {
            let child = match &*node {
                Node::Records(records) => {
                    let place = records.binary_search_by(|(other, _)| other.as_slice().cmp(key));
                    let record = place.ok().and_then(|place| records.get(place));
                    return Ok(record.map(|(_, value)| value.clone()));
                }
                Node::Pointers(children) => match children.get(child_for(children, key)) {
                    Some(child) => self.load_child(blocks, child, depth)?,
                    None => break,
                },
            };
            node = child;
        }
        Err(blocks.damaged())
    }

    /// Returns all records with a key that starts with `prefix`, in their order.
    pub(crate) fn list<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        prefix: &[u8],
    ) -> Result<Vec<(Key, Value)>> {
        let mut found = Vec::new();
        let root = self.load(blocks, self.root, 0)?;
        self.list_node(blocks, &root, 0, prefix, &mut found)?;
        Ok(found)
    }

    fn list_node<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        node: &Node,
        depth: usize,
        prefix: &[u8],
        found: &mut Vec<(Key, Value)>,
    ) -> Result<()> {
        match node {
            Node::Records(records) => {
                let first = records.partition_point(|(key, _)| key.as_slice() < prefix);
                let records = records.iter().skip(first);
                found.extend(
                    records
                        .take_while(|(key, _)| key.starts_with(prefix))
                        .cloned(),
                );
            }
            Node::Pointers(children) => {
                let first = child_for(children, prefix);
                let depth = depth.saturating_add(1);
                for (place, child) in children.iter().enumerate().skip(first) {
                    if place > first && !child.0.starts_with(prefix) {
                        break;
                    }
                    let node = self.load_child(blocks, child, depth)?;
                    self.list_node(blocks, &node, depth, prefix, found)?;
                }
            }
        }
        Ok(())
    }

    /// Returns the last record with a key that starts with `prefix`.
    pub(crate) fn last<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        prefix: &[u8],
    ) -> Result<Option<(Key, Value)>> {
        let is_before_end = |key: &[u8]| key < prefix || key.starts_with(prefix);
        let mut node = self.load(blocks, self.root, 0)?;
        for depth in 1.. {
            let child = match &*node {
                Node::Records(records) => {
                    let end = records.partition_point(|(key, _)| is_before_end(key));
                    let last = end.checked_sub(1).and_then(|last| records.get(last));
                    return Ok(last.filter(|(key, _)| key.starts_with(prefix)).cloned());
                }
                Node::Pointers(children) => {
                    // The key of a child is its first key. Thus the last child that
                    // starts before the end has the record, or no child has it.
                    let end = children.partition_point(|(key, _)| is_before_end(key));
                    match children.get(end.saturating_sub(1)) {
                        Some(child) => self.load_child(blocks, child, depth)?,
                        None => break,
                    }
                }
            };
            node = child;
        }
        Err(blocks.damaged())
    }

    /// Makes the tree of the next save, and returns its root. This tree stays as
    /// it is, until [`adopt`](Tree::adopt).
    pub(crate) fn update<D: Disk>(
        &mut self,
        draft: &mut Draft<'_, '_, D>,
        updates: Updates,
    ) -> Result<Pointer> {
        let largest = self.largest_item();
        let size = |(key, value): (&Key, &Option<Value>)| {
            key.len().saturating_add(value.as_ref().map_or(0, Vec::len))
        };
        if updates.iter().map(size).any(|size| size > largest) {
            return Err(Error::TooLarge);
        }
        let updates: Vec<_> = updates.into_iter().collect();
        let root = self.load(draft.blocks, self.root, 0)?;
        let mut nodes = self.updated(draft, self.root, &root, 0, &updates)?;
        loop {
            match nodes.as_slice() {
                // The record always has runs and changes, so it is never empty.
                [] => return Err(draft.blocks.damaged()),
                [(_, root)] => return Ok(*root),
                _ => nodes = self.write_pointers(draft, nodes)?,
            }
        }
    }

    /// Puts the tree of a complete save in the place of this one.
    pub(crate) fn adopt(&mut self, root: Pointer) {
        self.root = root;
    }

    /// Adds a node with its updates to the draft, as one or more blocks. Returns the
    /// first key and the pointer of each one. A node without items gives no block.
    fn updated<D: Disk>(
        &mut self,
        draft: &mut Draft<'_, '_, D>,
        pointer: Pointer,
        node: &Node,
        depth: usize,
        updates: &[(Key, Option<Value>)],
    ) -> Result<Vec<(Key, Pointer)>> {
        draft.remove_node(pointer)?;
        // A later save can put a different node into this block.
        self.memory.remove(&pointer.block);
        let children = match node {
            Node::Records(records) => {
                let records = merged(records, updates);
                let last_key = updates.last().map_or_default(|(key, _)| key.as_slice());
                let parts = split(records, self.space(), last_key, |(_, value)| value.len());
                return write(draft, parts.into_iter().map(Node::Records));
            }
            Node::Pointers(children) => children,
        };
        let depth = depth.saturating_add(1);
        let mut nodes = Vec::with_capacity(children.len().saturating_add(1));
        let mut updates = updates;
        let next_keys = children.iter().skip(1).map(|(key, _)| Some(key));
        for (child, next) in children.iter().zip(next_keys.chain([None])) {
            let count = next.map_or(updates.len(), |next| {
                updates.partition_point(|(key, _)| key < next)
            });
            let (own, later) = updates.split_at_checked(count).unwrap_or((updates, &[]));
            updates = later;
            if own.is_empty() {
                nodes.push(child.clone());
            } else {
                let node = self.load_child(draft.blocks, child, depth)?;
                nodes.extend(self.updated(draft, child.1, &node, depth, own)?);
            }
        }
        self.write_pointers(draft, nodes)
    }

    fn write_pointers<D: Disk>(
        &self,
        draft: &mut Draft<'_, '_, D>,
        pointers: Vec<(Key, Pointer)>,
    ) -> Result<Vec<(Key, Pointer)>> {
        let parts = split(pointers, self.space(), &[], |_| Pointer::SIZE);
        write(draft, parts.into_iter().map(Node::Pointers))
    }

    /// Bytes for items in a node.
    fn space(&self) -> usize {
        self.node_size.saturating_sub(NODE_START)
    }
}

/// Adds nodes to the draft. Returns the first key and the pointer of each one.
fn write<D: Disk>(
    draft: &mut Draft<'_, '_, D>,
    nodes: impl Iterator<Item = Node>,
) -> Result<Vec<(Key, Pointer)>> {
    let mut written = Vec::new();
    for node in nodes {
        if let Some(key) = node.first_key().cloned() {
            written.push((key, draft.add_node(node.to_block())?));
        }
    }
    Ok(written)
}

/// Returns `records` with the updates. The two lists are in the order of the keys.
fn merged(records: &[(Key, Value)], updates: &[(Key, Option<Value>)]) -> Vec<(Key, Value)> {
    let mut new = Vec::with_capacity(records.len().saturating_add(updates.len()));
    let mut old = records.iter().peekable();
    for (key, value) in updates {
        while let Some(record) = old.next_if(|(other, _)| other < key) {
            new.push(record.clone());
        }
        old.next_if(|(other, _)| other == key);
        if let Some(value) = value {
            new.push((key.clone(), value.clone()));
        }
    }
    new.extend(old.cloned());
    new
}

/// Divides items into parts of `space` bytes or less.
///
/// The next save often adds an item directly after `last_key`, the last one of this
/// save. An example is the next version of the same file. So the parts up to
/// `last_key` become full, and do not change any more. When `last_key` is near the
/// start, all parts get about the same size, so that each one has space for more
/// items.
fn split<T>(
    mut items: Vec<(Key, T)>,
    space: usize,
    last_key: &[u8],
    value_size: impl Fn(&(Key, T)) -> usize,
) -> Vec<Vec<(Key, T)>> {
    let size = |item: &(Key, T)| {
        ITEM_START
            .saturating_add(item.0.len())
            .saturating_add(value_size(item))
    };
    let sum = |items: &[(Key, T)]| items.iter().map(size).fold(0, usize::saturating_add);
    let total = sum(&items);
    if total <= space {
        return vec![items];
    }
    let end = items.partition_point(|(key, _)| key.as_slice() <= last_key);
    let mut later = items.split_off(end);
    if sum(&items) < total / 2 {
        items.append(&mut later);
        let count = total.div_ceil(space.max(1));
        return fill(items, total.div_ceil(count), size);
    }
    let mut parts = fill(items, space, size);
    // The later items did not change, so they fit in one part.
    let last = parts.last().map_or(0, |part| sum(part));
    match parts.last_mut() {
        Some(part) if last.saturating_add(sum(&later)) <= space => part.append(&mut later),
        _ => parts.push(later),
    }
    parts
}

/// Puts items into parts of `limit` bytes or less, from the start.
fn fill<T>(
    items: Vec<(Key, T)>,
    limit: usize,
    size: impl Fn(&(Key, T)) -> usize,
) -> Vec<Vec<(Key, T)>> {
    let mut parts = Vec::new();
    let mut part = Vec::new();
    let mut used: usize = 0;
    for item in items {
        let with_item = used.saturating_add(size(&item));
        // Two items always fit in a node, because an item uses one third of the
        // space or less. With two items in each part, the tree always ends in one
        // root.
        if with_item > limit && part.len() >= 2 {
            parts.push(core::mem::take(&mut part));
            used = size(&item);
        } else {
            used = with_item;
        }
        part.push(item);
    }
    parts.push(part);
    parts
}
