//! Blocks: a schematic with `ports`, written once and used any number of times.
//!
//! A sheet joins the design by net name, so it can be there only once. A block joins it by its
//! ports alone: each use names the net on every port and the reference of every part, and the
//! other nets become the use's own (`knob1.wiper`). The result is an ordinary flat schematic, so
//! nothing after `flatten` knows of blocks.

use crate::diag::Diags;
use crate::schematic::{NetStyle, PartFile, SchematicFile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// One use of a block, a `[[blocks]]` entry.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockUse {
    pub name: String,
    #[serde(rename = "use")]
    pub of: String,
    /// Port of the block to net of this schematic.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub nets: BTreeMap<String, String>,
    /// Reference in the block to reference on the board.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refs: BTreeMap<String, String>,
    /// Reference in the block to what this use has different from the block.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub change: BTreeMap<String, Change>,
}

/// What one use of a block has different in a part. The rest stays as in the block.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dnp: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
}

impl Change {
    fn apply(&self, part: &mut PartFile) {
        if self.value.is_some() {
            part.value.clone_from(&self.value);
        }
        if self.footprint.is_some() {
            part.footprint.clone_from(&self.footprint);
        }
        part.dnp = self.dnp.unwrap_or(part.dnp);
        part.fields.extend(self.fields.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
}

/// The name of a net. A file can only write `own`. A net that a use of a block keeps to itself also
/// has the way down to that use, so nothing written can name it and it joins nothing by name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetName {
    uses: Vec<String>,
    own: String,
}

impl NetName {
    pub fn written(own: &str) -> NetName {
        NetName { uses: Vec::new(), own: own.to_string() }
    }

    /// The name as a file writes it, if a file can.
    pub fn as_written(&self) -> Option<&str> {
        self.uses.is_empty().then_some(self.own.as_str())
    }

    /// The use of a block that keeps the net to itself.
    pub fn block(&self) -> Option<&str> {
        self.uses.first().map(String::as_str)
    }

    fn inside(&self, name: &str) -> NetName {
        let uses = std::iter::once(name.to_string()).chain(self.uses.iter().cloned()).collect();
        NetName { uses, own: self.own.clone() }
    }
}

impl std::fmt::Display for NetName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for name in &self.uses {
            write!(f, "{name}.")?;
        }
        f.write_str(&self.own)
    }
}

impl Serialize for NetName {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for NetName {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(NetName { uses: Vec::new(), own: String::deserialize(d)? })
    }
}

/// The uses of blocks in a design, and the parts inside them, each with the use it is in.
#[derive(Clone, Debug, Default)]
pub struct Inside {
    /// Name of the use to the block it is of.
    uses: BTreeMap<String, String>,
    pub refs: BTreeMap<String, String>,
    /// Block and net that `check_supplies` has reported.
    apart: BTreeSet<(String, String)>,
}

impl Inside {
    pub fn extend(&mut self, other: &Inside, d: &mut Diags) {
        for (name, of) in &other.uses {
            if self.uses.insert(name.clone(), of.clone()).is_some() {
                d.error(
                    format!("block {name}"),
                    "two blocks have this name, on different sheets; rename one",
                );
            }
        }
        self.apart.extend(other.apart.iter().cloned());
        self.refs.extend(other.refs.iter().map(|(r, b)| (r.clone(), b.clone())));
    }

    /// Reports the pins `file` takes from inside a block. `own` is what is inside `file` itself.
    pub fn guard(&self, file: &SchematicFile, own: &Inside, d: &mut Diags) {
        let pins =
            file.nets.iter().flat_map(|n| n.pins.iter().map(move |p| (n.name.to_string(), p)));
        let marks = file.no_connect.iter().map(|p| ("no_connect".to_string(), p));
        let analog = file.analog.iter().map(|p| ("analog".to_string(), p));
        for (at, pin) in pins.chain(marks).chain(analog) {
            let Some((r, _)) = pin.rsplit_once('.') else { continue };
            if let Some(block) = self.refs.get(r).filter(|_| !own.refs.contains_key(r)) {
                d.error(at, format!("{pin} is inside block {block}, join it through a port"));
            }
        }
    }

    /// Reports a supply that a block keeps to itself under the name of one of the design, once for
    /// all uses of the block.
    pub fn check_supplies(&mut self, whole: &SchematicFile, d: &mut Diags) {
        let written: HashSet<&str> =
            whole.nets.iter().filter_map(|n| n.name.as_written()).collect();
        for n in &whole.nets {
            // Deeper ones are for the block that has the use to report.
            let [name] = n.name.uses.as_slice() else { continue };
            let supply = n.style == Some(NetStyle::Power) || whole.rails.contains_key(&n.name);
            let own = &n.name.own;
            let Some(of) = self.uses.get(name).filter(|_| supply && written.contains(own.as_str()))
            else {
                continue;
            };
            if self.apart.insert((of.clone(), own.clone())) {
                d.warn(
                    format!("net {}", n.name),
                    format!(
                        "block {of} keeps a {own} of its own, which does not join {own} here; make it a port of the block, or give it another name"
                    ),
                );
            }
        }
    }
}

/// Reports the names in a joined design that a reader would take for another net.
pub fn check_names(whole: &SchematicFile, d: &mut Diags) {
    let written: HashSet<&str> = whole.nets.iter().filter_map(|n| n.name.as_written()).collect();
    for n in &whole.nets {
        let (at, name) = (format!("net {}", n.name), n.name.to_string());
        if let Some(block) = n.name.block() {
            if written.contains(name.as_str()) {
                d.error(
                    at,
                    format!(
                        "block {block} has a net of this name inside; name this one differently"
                    ),
                );
            }
        } else if n.style == Some(NetStyle::Power)
            && !whole.ports.is_empty()
            && !whole.ports.contains(&name)
        {
            d.warn(
                at,
                "a power symbol that is not a port, so each use of this block has its own and none joins the design's; make it a port, or drop `style`",
            );
        }
    }
}

impl BlockUse {
    /// The parts and nets of this use of `block`, whose own sheets and blocks are joined already.
    pub fn expand(&self, block: &SchematicFile, d: &mut Diags) -> (SchematicFile, Inside) {
        let at = format!("block {}", self.name);
        let locals: HashSet<&str> = block.parts.iter().map(|p| p.reference.as_str()).collect();
        for port in block.ports.iter().filter(|p| !self.nets.contains_key(*p)) {
            d.error(&at, format!("port `{port}` of `{}` is on no net, name it in `nets`", self.of));
        }
        for port in self.nets.keys().filter(|p| !block.ports.contains(p)) {
            let ports = block.ports.join(", ");
            d.error(&at, format!("`{}` has no port `{port}`; it has {ports}", self.of));
        }
        let named: BTreeSet<&String> = self.refs.keys().chain(self.change.keys()).collect();
        for r in named.into_iter().filter(|r| !locals.contains(r.as_str())) {
            d.error(&at, format!("`{}` has no part `{r}`", self.of));
        }
        let mut given: HashSet<&str> = HashSet::new();
        for r in self.refs.values().filter(|r| !given.insert(r)) {
            d.error(&at, format!("two parts are both named {r}"));
        }
        let mut missing: Vec<&str> =
            locals.into_iter().filter(|r| !self.refs.contains_key(*r)).collect();
        missing.sort_unstable();
        for r in missing {
            d.error(&at, format!("part `{r}` has no reference on the board, name it in `refs`"));
        }

        let reference =
            |r: &str| self.refs.get(r).cloned().unwrap_or_else(|| format!("{}.{r}", self.name));
        let port = |n: &NetName| n.as_written().and_then(|own| self.nets.get(own));
        let net = |n: &NetName| match port(n) {
            Some(outside) => NetName::written(outside),
            None => n.inside(&self.name),
        };
        let pin = |p: &String| match p.rsplit_once('.') {
            Some((r, pin)) => format!("{}.{pin}", reference(r)),
            None => p.clone(),
        };
        let mut out = block.clone();
        out.name = self.name.clone();
        out.ports.clear();
        for p in &mut out.parts {
            if let Some(change) = self.change.get(&p.reference) {
                change.apply(p);
            }
            p.reference = reference(&p.reference);
        }
        for n in &mut out.nets {
            if port(&n.name).is_some() {
                n.lend_class();
            }
            n.name = net(&n.name);
            n.pins = n.pins.iter().map(pin).collect();
        }
        out.no_connect = block.no_connect.iter().map(pin).collect();
        out.analog = block.analog.iter().map(pin).collect();
        // What a port carries is for the design to say, not for the block.
        out.rails = block
            .rails
            .iter()
            .filter(|(n, _)| port(n).is_none())
            .map(|(n, r)| (net(n), *r))
            .collect();

        let refs = out.parts.iter().map(|p| (p.reference.clone(), self.name.clone())).collect();
        let uses = BTreeMap::from([(self.name.clone(), self.of.clone())]);
        let inside = Inside { uses, refs, apart: BTreeSet::new() };
        (out, inside)
    }
}
