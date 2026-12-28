//! Mode script : un patch écrit en texte.
//!
//! ```text
//! clavier = keyboard(voices="4")
//! osc = oscillator(waveform="Scie", tune=-12)
//! sortie = output()
//! clavier.pitch -> osc.pitch
//! osc -> sortie
//! macro 1 = osc.tune
//! ```
//!
//! [`from_script`] produit le même [`Patch`] que l'éditeur de nœuds, et
//! [`to_script`] écrit n'importe quel patch sous cette forme.

use std::fmt;

use crate::{
    ClipNote, IMAGE_SIZE, MACRO_COUNT, MUTE_PORT, ModuleKind, NodeId, PARAM_PORT_PREFIX, Param,
    Patch, PortRef, TEXT_SIZE,
};

/// Erreur de lecture d'un script, avec la ligne fautive.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    /// Numéro de ligne, à partir de 1.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ligne {} : {}", self.line, self.message)
    }
}

impl std::error::Error for ScriptError {}

type Result<T> = std::result::Result<T, ScriptError>;

fn error<T>(line: usize, message: impl Into<String>) -> Result<T> {
    Err(ScriptError {
        line,
        message: message.into(),
    })
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Number(f32),
    Text(String),
    /// `=`, `(`, `)`, `{`, `}`, `[`, `]`, `,`, `.`, `:`, `@`.
    Symbol(char),
    Arrow,
}

impl Token {
    fn describe(&self) -> String {
        match self {
            Token::Word(word) => format!("« {word} »"),
            Token::Number(number) => format!("« {number} »"),
            Token::Text(text) => format!("\"{text}\""),
            Token::Symbol(symbol) => format!("« {symbol} »"),
            Token::Arrow => "« -> »".to_owned(),
        }
    }
}

fn tokenize(source: &str) -> Result<Vec<(Token, usize)>> {
    let mut tokens = Vec::new();
    let mut chars = source.chars().peekable();
    let mut line = 1;
    while let Some(&c) = chars.peek() {
        match c {
            '\n' => {
                line += 1;
                chars.next();
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            '#' => {
                while chars.peek().is_some_and(|&c| c != '\n') {
                    chars.next();
                }
            }
            '"' => {
                chars.next();
                let mut text = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            // Un programme tient sur plusieurs lignes.
                            Some('n') => text.push('\n'),
                            Some(escaped) => text.push(escaped),
                            None => return error(line, "texte non terminé"),
                        },
                        Some('\n') | None => return error(line, "texte non terminé"),
                        Some(c) => text.push(c),
                    }
                }
                tokens.push((Token::Text(text), line));
            }
            '-' | '+' | '0'..='9' => {
                let mut number = String::new();
                number.push(c);
                chars.next();
                if c == '-' && chars.peek() == Some(&'>') {
                    chars.next();
                    tokens.push((Token::Arrow, line));
                    continue;
                }
                while let Some(&c) = chars.peek() {
                    // Un point n'appartient au nombre que s'il est suivi
                    // d'un chiffre.
                    if c.is_ascii_digit() || c == 'e' || c == 'E' {
                        number.push(c);
                        chars.next();
                    } else if c == '.' {
                        let mut ahead = chars.clone();
                        ahead.next();
                        if !ahead.peek().is_some_and(char::is_ascii_digit) {
                            break;
                        }
                        number.push(c);
                        chars.next();
                    } else if (c == '-' || c == '+') && number.ends_with(['e', 'E']) {
                        number.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                match number.parse::<f32>() {
                    Ok(value) if value.is_finite() => tokens.push((Token::Number(value), line)),
                    _ => return error(line, format!("nombre illisible : « {number} »")),
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut word = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_alphanumeric() || c == '_' {
                        word.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push((Token::Word(word), line));
            }
            '=' | '(' | ')' | '{' | '}' | '[' | ']' | ',' | '.' | ':' | '@' => {
                tokens.push((Token::Symbol(c), line));
                chars.next();
            }
            other => return error(line, format!("caractère inattendu : « {other} »")),
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<(Token, usize)>,
    position: usize,
}

/// Modules déclarés à un niveau, par nom.
/// Noms d'un niveau ; un sous-patch porte aussi ceux de son contenu.
type Names = Vec<Name>;

struct Name {
    name: String,
    id: NodeId,
    /// Pour un sous-patch : les noms de son contenu.
    inner: Names,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position).map(|(token, _)| token)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens
            .get(self.position + offset)
            .map(|(token, _)| token)
    }

    /// Ligne du prochain mot, ou de la fin du script.
    fn line(&self) -> usize {
        self.tokens
            .get(self.position)
            .or(self.tokens.last())
            .map_or(1, |&(_, line)| line)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self
            .tokens
            .get(self.position)
            .map(|(token, _)| token.clone());
        self.position += 1;
        token
    }

    fn unexpected<T>(&self, wanted: &str) -> Result<T> {
        let found = match self.peek() {
            Some(token) => token.describe(),
            None => "la fin du script".to_owned(),
        };
        error(
            self.line(),
            format!("{wanted} attendu, mais {found} trouvé"),
        )
    }

    fn symbol(&mut self, symbol: char) -> Result<()> {
        if self.peek() == Some(&Token::Symbol(symbol)) {
            self.position += 1;
            Ok(())
        } else {
            self.unexpected(&format!("« {symbol} »"))
        }
    }

    fn accept(&mut self, symbol: char) -> bool {
        let found = self.peek() == Some(&Token::Symbol(symbol));
        if found {
            self.position += 1;
        }
        found
    }

    fn word(&mut self, wanted: &str) -> Result<String> {
        match self.peek() {
            Some(Token::Word(word)) => {
                let word = word.clone();
                self.position += 1;
                Ok(word)
            }
            _ => self.unexpected(wanted),
        }
    }

    fn number(&mut self, wanted: &str) -> Result<f32> {
        match self.peek() {
            Some(&Token::Number(number)) => {
                self.position += 1;
                Ok(number)
            }
            _ => self.unexpected(wanted),
        }
    }

    /// Lit les instructions d'un niveau, jusqu'à la fin du script ou à
    /// l'accolade fermante d'un sous-patch.
    fn level(&mut self, root: bool) -> Result<(Patch, Names)> {
        let mut patch = Patch::new();
        let mut names: Names = Vec::new();
        let mut placed = false;
        loop {
            match self.peek() {
                None if root => break,
                Some(Token::Symbol('}')) if !root => break,
                Some(Token::Word(word)) if word == "macro" && self.is_macro() => {
                    if !root {
                        return error(self.line(), "les macros se déclarent au niveau principal");
                    }
                    self.macro_statement(&mut patch, &names)?;
                }
                Some(Token::Word(_)) if self.peek_at(1) == Some(&Token::Symbol('=')) => {
                    placed |= self.declaration(&mut patch, &mut names)?;
                }
                Some(Token::Word(word)) if word == "expose" && self.is_exposure() => {
                    if root {
                        return error(self.line(), "les connecteurs se déclarent dans un groupe");
                    }
                    self.exposure(&mut patch, &names)?;
                }
                Some(Token::Word(_)) => self.cable(&mut patch, &names)?,
                _ => return self.unexpected("un nom de module"),
            }
        }
        // Un script sans aucune position : les modules sont disposés
        // automatiquement.
        if !placed {
            patch.auto_layout();
        }
        Ok((patch, names))
    }

    /// `expose in1 = …`, et non un câble partant d'un module nommé
    /// « expose ».
    fn is_exposure(&self) -> bool {
        matches!(self.peek_at(1), Some(Token::Word(_)))
            && self.peek_at(2) == Some(&Token::Symbol('='))
    }

    /// `expose in1 = module.port` : montre une prise du module sur le
    /// groupe, sous le nom `in1`. C'est une entrée si le module a une entrée
    /// de ce nom, une sortie sinon.
    fn exposure(&mut self, patch: &mut Patch, names: &Names) -> Result<()> {
        let line = self.line();
        self.position += 1;
        let id = self.word("un nom de connecteur")?;
        self.symbol('=')?;
        let (node, port, _) = self.endpoint(names)?;
        let Some(port) = port else {
            return error(line, "un connecteur montre une prise : « module.port »");
        };
        let input = patch
            .node(node)
            .is_some_and(|n| n.input_index(&port).is_some());
        patch
            .add_connector(crate::Connector {
                id,
                port: PortRef::new(node, &port),
                input,
            })
            .or_else(|e| error(line, e.to_string()))
    }

    fn is_macro(&self) -> bool {
        matches!(self.peek_at(1), Some(Token::Number(_)))
    }

    fn lookup(&self, names: &Names, name: &str, line: usize) -> Result<NodeId> {
        names
            .iter()
            .find(|known| known.name == name)
            .map(|known| known.id)
            .ok_or(ScriptError {
                line,
                message: format!("module inconnu : « {name} »"),
            })
    }

    /// `nom = type(réglages) @ x, y`. Renvoie `true` si une position est
    /// donnée.
    fn declaration(&mut self, patch: &mut Patch, names: &mut Names) -> Result<bool> {
        let line = self.line();
        let name = self.word("un nom de module")?;
        if names.iter().any(|known| known.name == name) {
            return error(line, format!("le nom « {name} » est déjà pris"));
        }
        self.symbol('=')?;
        let kind_line = self.line();
        let kind_name = self.word("un type de module")?;
        let Some(kind) = ModuleKind::from_id(&kind_name) else {
            let known: Vec<&str> = ModuleKind::EVERY.iter().map(|k| k.id()).collect();
            return error(
                kind_line,
                format!(
                    "type de module inconnu : « {kind_name} » (types : {})",
                    known.join(", ")
                ),
            );
        };

        let mut inner_names = Names::new();
        let id = if kind == ModuleKind::SubPatch {
            let label = match self.peek() {
                Some(Token::Text(text)) => {
                    let text = text.clone();
                    self.position += 1;
                    Some(text)
                }
                _ => None,
            };
            self.symbol('{')?;
            let (inner, names) = self.level(false)?;
            inner_names = names;
            self.symbol('}')?;
            patch.add_subpatch(inner, label, [0.0, 0.0])
        } else {
            let id = patch.add_node(kind, [0.0, 0.0]);
            self.symbol('(')?;
            while !self.accept(')') {
                self.setting(patch, id, kind)?;
                if !self.accept(',') && self.peek() != Some(&Token::Symbol(')')) {
                    return self.unexpected("« , » ou « ) »");
                }
            }
            id
        };
        names.push(Name {
            name,
            id,
            inner: inner_names,
        });

        if !self.accept('@') {
            return Ok(false);
        }
        let x = self.number("une position")?;
        self.symbol(',')?;
        let y = self.number("une position")?;
        let _ = patch.set_position(id, [x, y]);
        Ok(true)
    }

    /// `réglage=valeur`, à l'intérieur des parenthèses d'un module.
    fn setting(&mut self, patch: &mut Patch, id: NodeId, kind: ModuleKind) -> Result<()> {
        let line = self.line();
        let name = self.word("un nom de réglage")?;
        self.symbol('=')?;
        match (kind, name.as_str()) {
            (kind, "sample") if kind == ModuleKind::Sampler || kind.plays_sound() => {
                let Some(Token::Text(path)) = self.next() else {
                    return error(line, "le fichier d'un module s'écrit entre guillemets");
                };
                let _ = patch.set_sample(id, Some(path));
                return Ok(());
            }
            (
                ModuleKind::Output
                | ModuleKind::SurroundOutput
                | ModuleKind::Keyboard
                | ModuleKind::MidiInput
                | ModuleKind::MidiOutput,
                "device",
            )
            | (
                ModuleKind::Recorder
                | ModuleKind::SurroundRecorder
                | ModuleKind::Microphone
                | ModuleKind::Sound,
                "folder" | "file",
            ) => {
                let Some(Token::Text(text)) = self.next() else {
                    return error(line, format!("« {name} » s'écrit entre guillemets"));
                };
                let _ = if name == "device" {
                    patch.set_device(id, Some(text))
                } else if name == "file" {
                    patch.set_file_name(id, Some(text))
                } else {
                    patch.set_folder(id, Some(text))
                };
                return Ok(());
            }
            (ModuleKind::PianoRoll, "notes") => {
                let notes = self.notes()?;
                return patch
                    .set_notes(id, notes)
                    .or_else(|e| error(line, e.to_string()));
            }
            (ModuleKind::Text, "text") => {
                let Some(Token::Text(text)) = self.next() else {
                    return error(line, "« text » s'écrit entre guillemets");
                };
                let _ = patch.set_comment(id, text);
                return Ok(());
            }
            (ModuleKind::Image, "image") => {
                let Some(Token::Text(path)) = self.next() else {
                    return error(line, "le fichier d'une image s'écrit entre guillemets");
                };
                let _ = patch.set_image(id, Some(path));
                return Ok(());
            }
            (ModuleKind::Text | ModuleKind::Image, "width" | "height") => {
                let value = self.number("une taille")?.max(1.0);
                let size = patch.node(id).and_then(|node| node.program_size);
                let mut size = size.unwrap_or(match kind {
                    ModuleKind::Text => TEXT_SIZE,
                    _ => IMAGE_SIZE,
                });
                size[usize::from(name == "height")] = value;
                let _ = patch.set_program_size(id, Some(size));
                return Ok(());
            }
            (_, "label") => {
                let Some(Token::Text(text)) = self.next() else {
                    return error(line, "« label » s'écrit entre guillemets");
                };
                let _ = patch.set_label(id, Some(text));
                return Ok(());
            }
            (_, "cues") if kind.takes_cues() => {
                let Some(Token::Text(text)) = self.next() else {
                    return error(line, "« cues » s'écrit entre guillemets");
                };
                return patch
                    .set_cues(id, &text)
                    .or_else(|e| error(line, e.to_string()));
            }
            (_, "program") if kind.has_program() => {
                let Some(Token::Text(text)) = self.next() else {
                    return error(line, "« program » s'écrit entre guillemets");
                };
                return patch
                    .set_program(id, text)
                    .or_else(|e| error(line, e.to_string()));
            }
            _ => {}
        }
        let Some(param) = kind.params().iter().find(|p| p.id == name) else {
            let known: Vec<&str> = kind.params().iter().map(|p| p.id).collect();
            return error(
                line,
                format!(
                    "« {} » n'a pas de réglage « {name} » (réglages : {})",
                    kind.id(),
                    known.join(", ")
                ),
            );
        };
        let value = match self.next() {
            // Quand les choix sont des nombres (« 4 » voix, « +1 » octave),
            // un nombre désigne le choix de cette valeur, pas son rang.
            Some(Token::Number(value)) => {
                let numeric = !param.choices.is_empty()
                    && param.choices.iter().all(|c| c.parse::<f32>().is_ok());
                let choice = param
                    .choices
                    .iter()
                    .position(|choice| choice.parse::<f32>() == Ok(value));
                match choice {
                    Some(choice) => param.min + choice as f32,
                    None if numeric => {
                        return error(
                            line,
                            format!(
                                "{value} n'est pas une valeur de « {name} » (valeurs : {})",
                                param.choices.join(", ")
                            ),
                        );
                    }
                    None => value,
                }
            }
            // Une liste de choix accepte aussi le nom du choix.
            Some(Token::Text(text)) => {
                let lowered = text.to_lowercase();
                match param
                    .choices
                    .iter()
                    .position(|c| c.to_lowercase() == lowered)
                {
                    Some(choice) => param.min + choice as f32,
                    None => {
                        return error(
                            line,
                            format!(
                                "« {text} » n'est pas une valeur de « {name} » (valeurs : {})",
                                param.choices.join(", ")
                            ),
                        );
                    }
                }
            }
            _ => return error(line, format!("valeur attendue pour « {name} »")),
        };
        if !param.accepts(value) {
            return error(
                line,
                format!(
                    "{value} est hors limites pour « {name} » (de {} à {})",
                    param.min, param.max
                ),
            );
        }
        let _ = patch.set_param(id, param.id, value);
        Ok(())
    }

    /// `[début:durée:note, …]`
    fn notes(&mut self) -> Result<Vec<ClipNote>> {
        self.symbol('[')?;
        let mut notes = Vec::new();
        while !self.accept(']') {
            let start = self.number("le début d'une note")?;
            self.symbol(':')?;
            let length = self.number("la durée d'une note")?;
            self.symbol(':')?;
            let line = self.line();
            let note = self.number("une note MIDI")?;
            if !(0.0..=127.0).contains(&note) || note.fract() != 0.0 {
                return error(line, format!("{note} n'est pas une note MIDI (de 0 à 127)"));
            }
            notes.push(ClipNote {
                start,
                length,
                note: note as u8,
                velocity: 1.0,
                controls: [0.0; 3],
            });
            if !self.accept(',') && self.peek() != Some(&Token::Symbol(']')) {
                return self.unexpected("« , » ou « ] »");
            }
        }
        Ok(notes)
    }

    /// `module` ou `module.port`.
    fn endpoint(&mut self, names: &Names) -> Result<(NodeId, Option<String>, usize)> {
        let line = self.line();
        let name = self.word("un nom de module")?;
        let id = self.lookup(names, &name, line)?;
        let mut port = None;
        if self.accept('.') {
            let word = self.word("un nom de port")?;
            // `module.param.réglage` : la prise du réglage.
            port = Some(if word == "param" && self.accept('.') {
                format!("{PARAM_PORT_PREFIX}{}", self.word("un nom de réglage")?)
            } else {
                word
            });
        }
        Ok((id, port, line))
    }

    /// `source.sortie -> cible.entrée`. Le port peut être omis quand le
    /// module n'en a qu'un, ou une paire gauche / droite : c'est alors la
    /// gauche. L'entrée « velocity » d'une enveloppe, facultative, ne compte
    /// pas : `clavier.gate -> env` reste valable.
    fn cable(&mut self, patch: &mut Patch, names: &Names) -> Result<()> {
        let (from, from_port, line) = self.endpoint(names)?;
        if self.peek() != Some(&Token::Arrow) {
            return self.unexpected("« -> »");
        }
        self.position += 1;
        let (to, to_port, _) = self.endpoint(names)?;

        let only = |ports: Vec<String>, side: &str| match ports.as_slice() {
            [port] => Ok(port.clone()),
            [left, right] if right == "right" => Ok(left.clone()),
            [main, extra] if extra == "velocity" => Ok(main.clone()),
            _ => error(line, format!("précisez {side} ({})", ports.join(", "))),
        };
        let (Some(from_node), Some(to_node)) = (patch.node(from), patch.node(to)) else {
            return error(line, "module inconnu");
        };
        let from_port = match from_port {
            Some(port) => port,
            None => only(
                (0..from_node.output_count())
                    .filter_map(|i| from_node.output(i))
                    .map(|p| p.id)
                    .collect(),
                "la sortie",
            )?,
        };
        let to_port = match to_port {
            Some(port) => port,
            None => {
                // Les prises de réglage, et celle qui coupe le module, ne sont
                // jamais implicites.
                let ports = (0..to_node.input_count())
                    .filter_map(|i| to_node.input(i))
                    .map(|p| p.id)
                    .filter(|id| !id.starts_with(PARAM_PORT_PREFIX) && id != MUTE_PORT)
                    .collect();
                only(ports, "l'entrée")?
            }
        };
        patch
            .connect(PortRef::new(from, &from_port), PortRef::new(to, &to_port))
            .or_else(|e| error(line, e.to_string()))
    }

    /// `macro 1 = module.réglage`, ou `macro 1 = groupe.module.réglage` pour
    /// un module situé dans un sous-patch.
    fn macro_statement(&mut self, patch: &mut Patch, names: &Names) -> Result<()> {
        let line = self.line();
        self.position += 1;
        let number = self.number("un numéro de macro")?;
        if number.fract() != 0.0 || !(1.0..=MACRO_COUNT as f32).contains(&number) {
            return error(line, format!("les macros vont de 1 à {MACRO_COUNT}"));
        }
        self.symbol('=')?;
        let mut words = vec![self.word("un nom de module")?];
        while self.accept('.') {
            words.push(self.word("un nom de réglage")?);
        }
        let Some((param, modules)) = words.split_last().filter(|(_, m)| !m.is_empty()) else {
            return error(line, "une macro pilote un réglage : « module.réglage »");
        };
        // Tous les noms sauf le dernier module désignent des sous-patchs.
        let mut level = names;
        let mut ids = Vec::new();
        for name in modules {
            let Some(known) = level.iter().find(|known| known.name == *name) else {
                return error(line, format!("module inconnu : « {name} »"));
            };
            ids.push(known.id);
            level = &known.inner;
        }
        let Some((&node, path)) = ids.split_last() else {
            return error(line, "une macro pilote un réglage : « module.réglage »");
        };
        patch
            .assign_macro_at(number as usize - 1, path, node, param)
            .or_else(|e| error(line, e.to_string()))
    }
}

/// Lit un script et construit le patch qu'il décrit.
pub fn from_script(source: &str) -> Result<Patch> {
    from_script_named(source).map(|(patch, _)| patch)
}

/// Comme [`from_script`], avec le nom que le script donne à chaque module
/// du patch principal.
pub fn from_script_named(source: &str) -> Result<(Patch, Vec<(String, NodeId)>)> {
    let mut parser = Parser {
        tokens: tokenize(source)?,
        position: 0,
    };
    let (patch, names) = parser.level(true)?;
    patch
        .validate()
        .or_else(|e| error(parser.line(), e.to_string()))?;
    let names = names.into_iter().map(|n| (n.name, n.id)).collect();
    Ok((patch, names))
}

/// Port d'arrivée d'un câble, écrit comme dans un script : une prise de
/// réglage devient `param.réglage`.
fn script_port(port: &str) -> String {
    match port.strip_prefix(PARAM_PORT_PREFIX) {
        Some(param) => format!("param.{param}"),
        None => port.to_owned(),
    }
}

fn quote(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("\"{escaped}\"")
}

fn write_value(param: &Param, value: f32) -> String {
    match param.choices.get((value - param.min).round() as usize) {
        Some(choice) => quote(choice),
        None => value.to_string(),
    }
}

/// Noms donnés aux modules d'un niveau : le type suivi d'un numéro.
pub(crate) fn names_of(patch: &Patch) -> Vec<(NodeId, String)> {
    let mut names: Vec<(NodeId, String)> = Vec::new();
    for node in patch.nodes() {
        let count = patch
            .nodes()
            .iter()
            .take_while(|other| other.id != node.id)
            .filter(|other| other.kind == node.kind)
            .count();
        names.push((node.id, format!("{}{}", node.kind.id(), count + 1)));
    }
    names
}

fn write_level(patch: &Patch, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    let names = names_of(patch);
    let name = |id: NodeId| {
        names
            .iter()
            .find(|(known, _)| *known == id)
            .map_or("?", |(_, name)| name.as_str())
    };
    for node in patch.nodes() {
        out.push_str(&format!("{pad}{} = {}", name(node.id), node.kind.id()));
        if let Some(inner) = node.inner() {
            if let Some(label) = &node.label {
                out.push_str(&format!(" {}", quote(label)));
            }
            out.push_str(" {\n");
            write_level(inner, indent + 1, out);
            out.push_str(&format!("{pad}}}"));
        } else {
            let mut settings: Vec<String> = node
                .kind
                .params()
                .iter()
                .zip(node.param_values())
                .filter(|(param, value)| *value != param.default)
                .map(|(param, value)| format!("{}={}", param.id, write_value(param, value)))
                .collect();
            if let Some(label) = &node.label {
                settings.push(format!("label={}", quote(label)));
            }
            if let Some(sample) = &node.sample {
                settings.push(format!("sample={}", quote(sample)));
            }
            if let Some(device) = &node.device {
                settings.push(format!("device={}", quote(device)));
            }
            if let Some(folder) = &node.folder {
                settings.push(format!("folder={}", quote(folder)));
            }
            if let Some(name) = &node.file_name {
                settings.push(format!("file={}", quote(name)));
            }
            if !node.comment().is_empty() {
                settings.push(format!("text={}", quote(node.comment())));
            }
            if let Some(image) = &node.image {
                settings.push(format!("image={}", quote(image)));
            }
            // La taille d'un commentaire ou d'une image fait partie du
            // dessin du patch, comme les positions.
            if matches!(node.kind, ModuleKind::Text | ModuleKind::Image)
                && let Some([width, height]) = node.program_size
            {
                settings.push(format!("width={width}, height={height}"));
            }
            if !node.notes().is_empty() {
                let notes: Vec<String> = node
                    .notes()
                    .iter()
                    .map(|n| format!("{}:{}:{}", n.start, n.length, n.note))
                    .collect();
                settings.push(format!("notes=[{}]", notes.join(", ")));
            }
            if !node.cues().is_empty() {
                settings.push(format!("cues={}", quote(&node.cues().write())));
            }
            if !node.program().is_empty() {
                settings.push(format!("program={}", quote(node.program())));
            }
            out.push_str(&format!("({})", settings.join(", ")));
        }
        out.push_str(&format!(" @ {}, {}\n", node.position[0], node.position[1]));
    }
    if !patch.cables().is_empty() {
        out.push('\n');
    }
    for cable in patch.cables() {
        out.push_str(&format!(
            "{pad}{}.{} -> {}.{}\n",
            name(cable.from.node),
            cable.from.port,
            name(cable.to.node),
            script_port(&cable.to.port)
        ));
    }
    for connector in patch.connectors() {
        out.push_str(&format!(
            "{pad}expose {} = {}.{}\n",
            connector.id,
            name(connector.port.node),
            script_port(&connector.port.port)
        ));
    }
    let macros: Vec<String> = patch
        .macros()
        .iter()
        .enumerate()
        .filter_map(|(index, target)| {
            let target = target.as_ref()?;
            // Le nom de chaque sous-patch traversé, puis celui du module.
            let mut level = patch;
            let mut words = Vec::new();
            for &id in target.path.iter().chain([&target.node]) {
                let names = names_of(level);
                words.push(names.iter().find(|(known, _)| *known == id)?.1.clone());
                level = level.node(id).and_then(|n| n.inner()).unwrap_or(level);
            }
            Some(format!(
                "{pad}macro {} = {}.{}\n",
                index + 1,
                words.join("."),
                target.param
            ))
        })
        .collect();
    if !macros.is_empty() {
        out.push('\n');
        out.extend(macros);
    }
}

/// Écrit un patch sous forme de script. Seuls les réglages qui diffèrent de
/// leur valeur par défaut sont écrits.
pub fn to_script(patch: &Patch) -> String {
    let mut out = String::from("# Patch Ear\n");
    write_level(patch, 0, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cable, factory_presets};

    #[test]
    fn a_script_builds_the_patch_it_describes() {
        let patch = from_script(
            r#"
            # Un synthé minimal.
            clavier = keyboard(voices="4")
            osc = oscillator(waveform="scie", tune=-12)   # insensible à la casse
            filtre = filter(cutoff=800, resonance=0.5)
            env = envelope()
            ampli = vca()
            sortie = output(volume=0.3)

            clavier.pitch -> osc.pitch
            clavier.gate -> env    # une seule entrée : le port est implicite
            osc -> filtre.in
            filtre -> ampli.in
            env -> ampli.cv
            ampli -> sortie
            macro 2 = filtre.cutoff
            "#,
        )
        .unwrap();
        assert_eq!(patch.validate(), Ok(()));
        let kinds: Vec<ModuleKind> = patch.nodes().iter().map(|n| n.kind).collect();
        assert_eq!(
            kinds,
            [
                ModuleKind::Keyboard,
                ModuleKind::Oscillator,
                ModuleKind::Filter,
                ModuleKind::Envelope,
                ModuleKind::Vca,
                ModuleKind::Output
            ]
        );
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        assert_eq!(patch.node(ids[0]).unwrap().param("voices"), Some(2.0));
        // Un choix numérique s'écrit aussi sans guillemets, par sa valeur.
        let poly = from_script("k = keyboard(voices=4, octave=-1)").unwrap();
        assert_eq!(poly.nodes()[0].param("voices"), Some(2.0), "quatre voix");
        assert_eq!(
            poly.nodes()[0].param("octave"),
            Some(2.0),
            "une octave plus bas"
        );
        // Un choix nommé s'écrit aussi par son rang.
        let square = from_script("o = oscillator(waveform=2)").unwrap();
        assert_eq!(square.nodes()[0].param("waveform"), Some(2.0));
        assert!(
            from_script("k = keyboard(voices=3)").is_err(),
            "pas de réglage à 3 voix"
        );
        assert_eq!(patch.node(ids[1]).unwrap().param("waveform"), Some(1.0));
        assert_eq!(patch.node(ids[1]).unwrap().param("tune"), Some(-12.0));
        assert_eq!(patch.node(ids[2]).unwrap().param("resonance"), Some(0.5));
        assert_eq!(patch.cables().len(), 6);
        assert!(patch.cables().contains(&Cable {
            from: PortRef::new(ids[0], "gate"),
            to: PortRef::new(ids[3], "gate"),
        }));
        assert_eq!(patch.macro_of(ids[2], "cutoff"), Some(1));
        // Sans position dans le script, les modules sont disposés tout seuls.
        assert!(patch.nodes().iter().any(|n| n.position != [0.0, 0.0]));
    }

    #[test]
    fn writing_then_reading_a_patch_gives_the_same_patch() {
        let mut patches: Vec<(String, Patch)> = factory_presets()
            .into_iter()
            .map(|(name, patch)| (name.to_owned(), patch))
            .collect();
        let mut tuned = Patch::default_synth();
        let filter = tuned.nodes()[1].id;
        tuned.set_param(filter, "cutoff", 1234.5).unwrap();
        tuned.assign_macro(7, filter, "resonance").unwrap();
        patches.push(("réglé".to_owned(), tuned));

        for (name, patch) in patches {
            let script = to_script(&patch);
            let (mut read, names) =
                from_script_named(&script).unwrap_or_else(|e| panic!("{name} : {e}\n{script}"));
            // La forme du morceau n'est pas dans le script : elle reste
            // celle du patch où il s'applique, comme la boucle de lecture,
            // les groupes de pistes et la « Box ».
            read.set_form(patch.form_text().to_owned()).unwrap();
            read.set_playback_loop(patch.playback_loop());
            read.adopt_tracks(&patch, &names);
            assert_eq!(read, patch, "{name}\n{script}");
            assert_eq!(to_script(&read), script, "{name}");
        }
    }

    #[test]
    fn a_tempo_program_survives_the_round_trip() {
        let script = "t = tempo(loop=\"Non\", program=\"60@20s 120@10s\\n>40@5s\")\n";
        let patch = from_script(script).unwrap();
        let tempo = &patch.nodes()[0];
        assert_eq!(tempo.program(), "60@20s 120@10s\n>40@5s");
        assert_eq!(tempo.segments().len(), 3);
        assert_eq!(tempo.param("loop"), Some(0.0));
        let written = to_script(&patch);
        assert_eq!(from_script(&written).unwrap().to_json(), patch.to_json());
        let error = from_script("t = tempo(program=\"60 500\")\n").unwrap_err();
        assert!(error.message.contains("plage"), "{}", error.message);
    }

    #[test]
    fn subpatches_samples_and_notes_survive_the_round_trip() {
        let mut patch = Patch::default_synth();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let group = patch.group(&[ids[0], ids[1]]).unwrap();
        patch
            .set_label(group, Some("Voix \"A\"".to_owned()))
            .unwrap();
        let sampler = patch.add_node(ModuleKind::Sampler, [10.0, 400.0]);
        patch
            .set_sample(sampler, Some("/sons/grosse caisse.wav".to_owned()))
            .unwrap();
        let roll = patch.add_node(ModuleKind::PianoRoll, [10.0, 600.0]);
        patch
            .set_notes(
                roll,
                vec![
                    ClipNote {
                        start: 0.0,
                        length: 0.5,
                        note: 60,
                        velocity: 1.0,
                        controls: [0.0; 3],
                    },
                    ClipNote {
                        start: 1.25,
                        length: 2.0,
                        note: 67,
                        velocity: 1.0,
                        controls: [0.0; 3],
                    },
                ],
            )
            .unwrap();

        let script = to_script(&patch);
        let read = from_script(&script).unwrap_or_else(|e| panic!("{e}\n{script}"));
        assert_eq!(read.validate(), Ok(()));
        // Les identifiants sont renumérotés, mais le script est le même.
        assert_eq!(to_script(&read), script);
        let sub = read
            .nodes()
            .iter()
            .find(|n| n.kind == ModuleKind::SubPatch)
            .unwrap();
        assert_eq!(sub.label.as_deref(), Some("Voix \"A\""));
        assert_eq!(sub.inner().unwrap().nodes().len(), 2);
        assert_eq!(sub.inner().unwrap().connectors().len(), 2);
        assert!(script.contains("expose in1 = "), "{script}");
        let sampler = read
            .nodes()
            .iter()
            .find(|n| n.kind == ModuleKind::Sampler)
            .unwrap();
        assert_eq!(sampler.sample.as_deref(), Some("/sons/grosse caisse.wav"));
        let roll = read
            .nodes()
            .iter()
            .find(|n| n.kind == ModuleKind::PianoRoll)
            .unwrap();
        assert_eq!(roll.notes().len(), 2);
        assert_eq!(roll.notes()[1].start, 1.25);
    }

    fn fails(script: &str) -> ScriptError {
        from_script(script).expect_err(script)
    }

    #[test]
    fn mistakes_are_reported_with_their_line() {
        let error = fails("a = oscillator()\nb = oscilateur()");
        assert_eq!(error.line, 2);
        assert!(error.message.contains("type de module inconnu"), "{error}");
        assert!(
            error.message.contains("oscillator"),
            "les types sont listés"
        );

        let error = fails("a = oscillator(volume=1)");
        assert!(
            error.message.contains("n'a pas de réglage « volume »"),
            "{error}"
        );
        assert!(
            error.message.contains("waveform"),
            "les réglages sont listés"
        );

        let error = fails("a = filter(\n  cutoff=5\n)");
        assert_eq!(error.line, 2);
        assert!(error.message.contains("hors limites"), "{error}");

        let error = fails("a = oscillator(waveform=\"Rond\")");
        assert!(error.message.contains("Sinus"), "{error}");

        let error = fails("a = oscillator()\n\na.out -> b.in");
        assert_eq!(
            (error.line, error.message.as_str()),
            (3, "module inconnu : « b »")
        );

        let error = fails("a = oscillator()\na = filter()");
        assert!(error.message.contains("déjà pris"), "{error}");

        // Un filtre a deux entrées : il faut dire laquelle.
        let error = fails("a = oscillator()\nf = filter()\na -> f");
        assert!(
            error.message.contains("précisez l'entrée (in, cutoff)"),
            "{error}"
        );

        // Les règles du patch s'appliquent : types de ports, boucles.
        let error = fails("e = envelope()\nf = filter()\ne.out -> f.in");
        assert_eq!(error.line, 3);
        let error = fails("f = filter()\ng = filter()\nf.out -> g.in\ng.out -> f.in");
        assert!(error.message.contains("boucle"), "{error}");

        let error = fails("a = oscillator()\nmacro 9 = a.tune");
        assert!(error.message.contains("de 1 à 8"), "{error}");
        let error = fails("a = sub_patch {\n b = oscillator()\n macro 1 = b.tune\n}");
        assert_eq!(error.line, 3);

        for broken in [
            "a = ",
            "a = oscillator(",
            "a oscillator()",
            "a = sub_patch {",
            "\"x",
            "a = oscillator() §",
        ] {
            fails(broken);
        }
    }

    #[test]
    fn an_empty_script_is_an_empty_patch() {
        assert_eq!(from_script("").unwrap(), Patch::new());
        assert_eq!(from_script("# rien\n\n").unwrap(), Patch::new());
        assert_eq!(to_script(&Patch::new()), "# Patch Ear\n");
    }

    #[test]
    fn a_soundtrack_is_written_with_its_file_and_its_times() {
        let script = "bande = soundtrack(sample=\"/sons/pluie.mp3\", offset=-2, length=12.5, \
                      fade_in=1)\nsortie = output()\nbande.out -> sortie.in";
        let patch = crate::from_script(script).unwrap();
        let node = &patch.nodes()[0];
        assert_eq!(node.kind, ModuleKind::Soundtrack);
        assert_eq!(node.sample.as_deref(), Some("/sons/pluie.mp3"));
        let region = node.sound_region(None).unwrap();
        assert_eq!(
            (region.lead, region.length, region.fade_in),
            (2.0, 12.5, 1.0)
        );
        // Et il se relit tel quel.
        let again = crate::from_script(&crate::to_script(&patch)).unwrap();
        assert_eq!(again.nodes()[0].sample, node.sample);
        assert_eq!(again.nodes()[0].sound_region(None), Some(region));
    }
}
