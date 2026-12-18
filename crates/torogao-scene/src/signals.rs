//! The signal table: connections declared in scene files (and
//! made at runtime), resolved against a live tree, and emitted
//! deterministically.
//!
//! A connection binds a signal on one node to a method name on
//! another. The core does not execute methods — it produces
//! [`Delivery`] values, in connection order, for the host to
//! dispatch. That split is deliberate: hosts (a game, the
//! inspect command, a test) decide what a method call means,
//! and tests can assert the exact delivery stream. Binding is
//! strict: a connection whose source or target node does not
//! exist is refused at bind time, and a duplicate connection
//! is refused at connect time (Godot's own contracts).

use crate::scene::ConnectionDef;
use crate::tree::{NodeId, SceneError, SceneTree};
use crate::value::Value;

/// One bound connection.
#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    pub from: NodeId,
    pub signal: String,
    pub to: NodeId,
    pub method: String,
    /// Extra arguments appended to every emission's arguments.
    pub binds: Vec<Value>,
    pub flags: i64,
}

/// One delivery produced by an emission: a method call the host
/// is asked to make, with its full argument list (emission
/// arguments followed by the connection's binds).
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub to: NodeId,
    pub method: String,
    pub args: Vec<Value>,
}

/// The connection table for one live tree.
#[derive(Clone, Debug, Default)]
pub struct SignalTable {
    connections: Vec<Connection>,
}

impl SignalTable {
    pub fn new() -> SignalTable {
        SignalTable::default()
    }

    /// Bind a scene definition's connections against a live
    /// tree whose root is `root`. Every path must resolve.
    pub fn bind(
        tree: &SceneTree,
        root: NodeId,
        defs: &[ConnectionDef],
    ) -> Result<SignalTable, SceneError> {
        let mut table = SignalTable::new();
        for def in defs {
            let from = tree
                .get_node_from(root, &def.from)
                .ok_or_else(|| SceneError::Signal {
                    message: format!(
                        "connection source {:?} (signal {:?}) does not resolve",
                        def.from, def.signal
                    ),
                })?;
            let to = tree
                .get_node_from(root, &def.to)
                .ok_or_else(|| SceneError::Signal {
                    message: format!(
                        "connection target {:?} (method {:?}) does not resolve",
                        def.to, def.method
                    ),
                })?;
            table.connections.push(Connection {
                from,
                signal: def.signal.clone(),
                to,
                method: def.method.clone(),
                binds: def.binds.clone(),
                flags: def.flags,
            });
        }
        Ok(table)
    }

    /// Make a connection at runtime. Refuses a duplicate
    /// (same source, signal, target, and method).
    pub fn connect(
        &mut self,
        connection: Connection,
    ) -> Result<(), SceneError> {
        if self.is_connected(
            connection.from,
            &connection.signal,
            connection.to,
            &connection.method,
        ) {
            return Err(SceneError::Signal {
                message: format!(
                    "duplicate connection: signal {:?} to method {:?}",
                    connection.signal, connection.method
                ),
            });
        }
        self.connections.push(connection);
        Ok(())
    }

    /// Remove a connection; returns whether one was removed.
    pub fn disconnect(
        &mut self,
        from: NodeId,
        signal: &str,
        to: NodeId,
        method: &str,
    ) -> bool {
        let before = self.connections.len();
        self.connections.retain(|c| {
            !(c.from == from && c.signal == signal && c.to == to && c.method == method)
        });
        self.connections.len() != before
    }

    pub fn is_connected(&self, from: NodeId, signal: &str, to: NodeId, method: &str) -> bool {
        self.connections.iter().any(|c| {
            c.from == from && c.signal == signal && c.to == to && c.method == method
        })
    }

    pub fn len(&self) -> usize {
        self.connections.len()
    }

    pub fn is_empty(&self) -> bool {
        self.connections.is_empty()
    }

    pub fn connections(&self) -> &[Connection] {
        &self.connections
    }

    /// Emit `signal` from `from`: the deliveries for every
    /// connection on that signal, in connection order. A
    /// signal with no connections delivers nothing (an empty
    /// vec, not an error — Godot emits unconnected signals
    /// freely).
    pub fn emit(&self, from: NodeId, signal: &str, args: &[Value]) -> Vec<Delivery> {
        let mut out = Vec::new();
        for c in &self.connections {
            if c.from == from && c.signal == signal {
                let mut full_args = args.to_vec();
                full_args.extend(c.binds.iter().cloned());
                out.push(Delivery {
                    to: c.to,
                    method: c.method.clone(),
                    args: full_args,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;
    use crate::scene::define;
    use crate::text::parse;

    fn bound_table() -> (SceneTree, SignalTable) {
        let text = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node\"]\n\n[node name=\"Btn\" type=\"Button\" parent=\".\"]\n\n[connection signal=\"pressed\" from=\"Btn\" to=\".\" method=\"_on_pressed\" binds=[7]]\n";
        let raw = parse(text).expect("parse");
        let crate::scene::FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        let root = tree.instantiate(&def, &registry).expect("instantiate");
        let table = SignalTable::bind(&tree, root, &def.connections).expect("bind");
        (tree, table)
    }

    #[test]
    fn emission_delivers_with_binds_appended() {
        let (tree, table) = bound_table();
        let btn = tree.get_node("Btn").expect("btn");
        let deliveries = table.emit(btn, "pressed", &[]);
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].method, "_on_pressed");
        assert_eq!(deliveries[0].args, vec![Value::Int(7)]);
    }

    #[test]
    fn unconnected_signal_delivers_nothing() {
        let (tree, table) = bound_table();
        let btn = tree.get_node("Btn").expect("btn");
        assert!(table.emit(btn, "mouse_entered", &[]).is_empty());
    }

    #[test]
    fn duplicate_connection_is_refused() {
        let (tree, mut table) = bound_table();
        let btn = tree.get_node("Btn").expect("btn");
        let root = tree.root().expect("root");
        let dup = Connection {
            from: btn,
            signal: "pressed".to_string(),
            to: root,
            method: "_on_pressed".to_string(),
            binds: vec![],
            flags: 0,
        };
        assert!(table.connect(dup).is_err());
    }

    #[test]
    fn connection_to_a_missing_node_is_refused_at_bind() {
        let text = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node\"]\n\n[connection signal=\"pressed\" from=\"Ghost\" to=\".\" method=\"_on\"]\n";
        let raw = parse(text).expect("parse");
        let crate::scene::FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        let root = tree.instantiate(&def, &registry).expect("instantiate");
        assert!(SignalTable::bind(&tree, root, &def.connections).is_err());
    }
}
