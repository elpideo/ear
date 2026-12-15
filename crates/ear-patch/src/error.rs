use std::fmt;

use crate::{NodeId, SignalKind};

/// Raison pour laquelle un patch, ou une modification de patch, est refusé.
#[derive(Clone, Debug, PartialEq)]
pub enum PatchError {
    UnknownNode(NodeId),
    DuplicateNode(NodeId),
    /// Un identifiant de nœud n'est pas inférieur à `next_id`.
    InvalidNodeId(NodeId),
    UnknownInput {
        node: NodeId,
        port: String,
    },
    UnknownOutput {
        node: NodeId,
        port: String,
    },
    UnknownParam {
        node: NodeId,
        param: String,
    },
    ParamOutOfRange {
        node: NodeId,
        param: String,
        value: f32,
    },
    IncompatiblePorts {
        from: SignalKind,
        to: SignalKind,
    },
    DuplicateCable,
    /// Sous-patch sans contenu, trop imbriqué, ou contenu posé sur un autre
    /// module.
    InvalidSubPatch(NodeId),
    /// Connecteur de groupe en double, ou qui ne désigne aucun port.
    InvalidConnector(String),
    /// Rien à regrouper.
    EmptySelection,
    /// Notes de piano roll invalides, ou posées sur un autre module.
    InvalidNotes(NodeId),
    /// Programme illisible : nœud et raison.
    InvalidProgram(NodeId, String),
    /// Numéro de macro hors limites, ou macros incohérentes.
    UnknownMacro(usize),
    /// Le câblage forme une boucle sans retard.
    Cycle,
    UnsupportedVersion(u32),
    /// Préréglage d'un autre type de module : celui du préréglage.
    WrongModule(crate::ModuleKind),
    /// Le texte n'est pas un patch lisible.
    Format(String),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNode(id) => write!(f, "nœud {} inconnu", id.0),
            Self::DuplicateNode(id) => write!(f, "identifiant de nœud {} en double", id.0),
            Self::InvalidNodeId(id) => write!(f, "identifiant de nœud {} invalide", id.0),
            Self::UnknownInput { node, port } => {
                write!(f, "le nœud {} n'a pas d'entrée « {port} »", node.0)
            }
            Self::UnknownOutput { node, port } => {
                write!(f, "le nœud {} n'a pas de sortie « {port} »", node.0)
            }
            Self::UnknownParam { node, param } => {
                write!(f, "le nœud {} n'a pas de paramètre « {param} »", node.0)
            }
            Self::ParamOutOfRange { node, param, value } => write!(
                f,
                "valeur {value} hors limites pour le paramètre « {param} » du nœud {}",
                node.0
            ),
            Self::IncompatiblePorts { from, to } => {
                write!(
                    f,
                    "une sortie {from:?} ne peut pas alimenter une entrée {to:?}"
                )
            }
            Self::DuplicateCable => write!(f, "ce câble existe déjà"),
            Self::InvalidSubPatch(id) => write!(f, "sous-patch {} invalide", id.0),
            Self::InvalidConnector(id) => write!(f, "connecteur de groupe « {id} » invalide"),
            Self::EmptySelection => write!(f, "aucun module sélectionné"),
            Self::InvalidNotes(id) => write!(f, "notes invalides sur le nœud {}", id.0),
            Self::InvalidProgram(id, reason) => {
                write!(f, "programme du nœud {} : {reason}", id.0)
            }
            Self::UnknownMacro(index) => write!(f, "macro {} invalide", index + 1),
            Self::Cycle => write!(f, "le câblage forme une boucle"),
            Self::UnsupportedVersion(v) => write!(f, "version de format {v} non prise en charge"),
            Self::WrongModule(kind) => {
                write!(
                    f,
                    "ce préréglage est fait pour un module « {} »",
                    kind.label()
                )
            }
            Self::Format(message) => write!(f, "patch illisible : {message}"),
        }
    }
}

impl std::error::Error for PatchError {}
