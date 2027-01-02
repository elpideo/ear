//! Outil `ear_generate` : ce que font les boutons « Proposer », « Varier »
//! et « Composer », demandé par un assistant. Rien n'est caché : ce qui est
//! tiré est un texte de Motif ou de Percussions, renvoyé à l'assistant, et
//! écrit dans le morceau seulement s'il le demande (`apply`).

use std::hash::{BuildHasher, Hasher};

use ear_patch::{
    Form, Learned, ModuleKind, NodeId, Patch, Place, Plan, Style, Taste, Unvaried, Variation,
    Voice, compose, followed, generate, vary,
};
use ear_ui::{Change, PatchEditor, section_text, section_written};
use serde_json::{Value, json};

/// Répond à l'outil : le texte de la réponse, et ce qui a changé dans le
/// morceau.
pub fn remote_generate(
    editor: &mut PatchEditor,
    patch: &mut Patch,
    args: &Value,
) -> Result<(String, Vec<Change>), String> {
    let what = args["what"]
        .as_str()
        .ok_or("« what » manquant : bass, chords, arpeggio, melody, drums, variation ou song")?;
    let seed = seed(args)?;
    let apply = match &args["apply"] {
        Value::Null => false,
        Value::Bool(apply) => *apply,
        _ => return Err("« apply » : true ou false".to_owned()),
    };
    let (mut report, changes) = match what.trim().to_lowercase().as_str() {
        "song" => song(editor, patch, args, seed, apply)?,
        "variation" => variation(patch, args, seed, apply)?,
        other => match Voice::named(other) {
            Some(voice) => proposal(patch, args, voice, seed, apply)?,
            None => {
                return Err(format!(
                    "« what » inconnu : {other}. Une voix (bass, chords, arpeggio, melody, \
                     drums), « variation » ou « song »"
                ));
            }
        },
    };
    report["seed"] = json!(seed);
    report["applied"] = json!(apply);
    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    Ok((text, changes))
}

/// La graine donnée ; sans elle, une graine tirée au hasard, que la réponse
/// redonne pour retrouver le même tirage.
fn seed(args: &Value) -> Result<u64, String> {
    match &args["seed"] {
        Value::Null => {
            let random = std::collections::hash_map::RandomState::new();
            Ok(random.build_hasher().finish() % 1_000_000)
        }
        seed => seed
            .as_u64()
            .ok_or_else(|| "« seed » : un nombre entier, zéro ou plus".to_owned()),
    }
}

/// Réglage `name`, de 0 à 1 ; `default` s'il n'est pas donné.
fn amount(args: &Value, name: &str, default: f32) -> Result<f32, String> {
    match &args[name] {
        Value::Null => Ok(default),
        value => value
            .as_f64()
            .map(|value| (value as f32).clamp(0.0, 1.0))
            .ok_or_else(|| format!("« {name} » : un nombre de 0 à 1")),
    }
}

/// Texte `name`, s'il est donné et n'est pas vide.
fn word<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    match &args[name] {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.trim()).filter(|text| !text.is_empty())),
        _ => Err(format!("« {name} » : un texte")),
    }
}

/// Refuse une section que la forme ne joue pas : son texte ne s'entendrait
/// jamais.
fn played(form: &Form, section: Option<&str>) -> Result<(), String> {
    let Some(section) = section else {
        return Ok(());
    };
    if form.parts.is_empty() {
        return Err(format!(
            "le morceau n'a pas de forme, donc pas de section « {section} » : donnez-la \
             par ear_transport (« form »), ou ne donnez pas de section"
        ));
    }
    if form.parts.iter().any(|part| part.name == section) {
        return Ok(());
    }
    let mut names: Vec<&str> = Vec::new();
    for part in &form.parts {
        if !names.contains(&part.name.as_str()) {
            names.push(&part.name);
        }
    }
    Err(format!(
        "la forme n'a pas de section « {section} » ; elle a : {}",
        names.join(", ")
    ))
}

/// Le module que désigne `node`, s'il est donné : son chemin, son type et
/// son texte.
fn module(
    patch: &Patch,
    node: &Value,
) -> Result<Option<(Vec<NodeId>, ModuleKind, String)>, String> {
    if node.is_null() {
        return Ok(None);
    }
    let key: Option<Vec<NodeId>> = match node {
        Value::Array(ids) => ids.iter().map(|id| id.as_u64().map(NodeId)).collect(),
        other => other.as_u64().map(|id| vec![NodeId(id)]),
    };
    let wrong = "« node » : l'identifiant d'un module, ou le chemin jusqu'à lui dans ses \
                 groupes (champ « node » de ear_get_patch)";
    let key = key.ok_or(wrong)?;
    let (id, path) = key.split_last().ok_or(wrong)?;
    let found = patch.subpatch(path).and_then(|level| level.node(*id));
    let found = found.ok_or_else(|| format!("pas de module {} à cet endroit", id.0))?;
    Ok(Some((key.clone(), found.kind, found.program().to_owned())))
}

/// Écrit `text` dans le module de chemin `key`.
fn write(patch: &mut Patch, key: &[NodeId], text: String) -> Result<Vec<Change>, String> {
    let (id, path) = key.split_last().ok_or("module introuvable")?;
    let level = patch.subpatch_mut(path).ok_or("module introuvable")?;
    level.set_program(*id, text).map_err(|e| e.to_string())?;
    Ok(vec![Change::Structure])
}

/// Une voix : ce que tire « Proposer ».
fn proposal(
    patch: &mut Patch,
    args: &Value,
    voice: Voice,
    seed: u64,
    apply: bool,
) -> Result<(Value, Vec<Change>), String> {
    let section = word(args, "section")?;
    let form = patch.form();
    played(&form, section)?;
    let defaults = Taste::default();
    let taste = Taste {
        density: amount(args, "density", defaults.density)?,
        range: amount(args, "range", defaults.range)?,
        motion: amount(args, "motion", defaults.motion)?,
        surprise: amount(args, "surprise", defaults.surprise)?,
    };
    let target = module(patch, &args["node"])?;
    if let Some((_, kind, _)) = &target {
        if *kind != voice.module() {
            return Err(match voice {
                Voice::Drums => "la batterie s'écrit dans un module « Percussions » (percussion)",
                _ => "cette voix s'écrit dans un module « Motif » (pattern)",
            }
            .to_owned());
        }
    }
    let place = Place::of(&form, section);
    let text = generate(voice, taste, seed, &form, place);
    let mut report = json!({
        "what": voice.id(),
        "section": section,
        "bars": place.bars,
        "text": text,
    });
    let mut changes = Vec::new();
    if apply {
        let (key, _, program) =
            target.ok_or("« apply » : donnez dans « node » le module où écrire")?;
        let program = section_written(&program, section, &text);
        changes = write(patch, &key, program.clone())?;
        report["program"] = json!(program);
    }
    Ok((report, changes))
}

/// Ce qui empêche de varier un texte.
fn refusal(error: Unvaried) -> String {
    match error {
        Unvaried::Empty => "rien à varier ici : aucune note n'est écrite".to_owned(),
        Unvaried::Calls => "ce texte ne fait qu'appeler des phrases : elles se varient dans \
                            leur module « Phrases »"
            .to_owned(),
        Unvaried::Unreadable(error) => format!("ce texte ne se lit pas : {}", error.message),
    }
}

/// Une autre version d'un texte déjà écrit : ce que tire « Varier ».
fn variation(
    patch: &mut Patch,
    args: &Value,
    seed: u64,
    apply: bool,
) -> Result<(Value, Vec<Change>), String> {
    let (key, kind, program) = module(patch, &args["node"])?
        .ok_or("« node » manquant : le module dont varier le texte")?;
    let phrases = kind == ModuleKind::Phrases;
    let drums = kind == ModuleKind::Percussion;
    if !phrases && !drums && kind != ModuleKind::Pattern {
        return Err(
            "une variation part d'un module « Motif », « Percussions » ou « Phrases »".to_owned(),
        );
    }
    let section = word(args, "section")?;
    let into = word(args, "into")?.or(section);
    if phrases && section.is_none() {
        return Err("« section » manquant : le nom de la phrase à varier".to_owned());
    }
    if !phrases {
        played(&patch.form(), into)?;
    }
    let original = section_text(&program, section).ok_or_else(|| match (phrases, section) {
        (true, Some(name)) => format!("ce module n'a pas de phrase « {name} »"),
        (_, name) => format!(
            "ce module n'a pas de texte pour la section « {} »",
            name.unwrap_or_default()
        ),
    })?;
    let defaults = Variation::default();
    let amount = Variation {
        ornaments: amount(args, "ornaments", defaults.ornaments)?,
        rhythm: amount(args, "rhythm", defaults.rhythm)?,
        notes: amount(args, "notes", defaults.notes)?,
    };
    let tonality = patch.key();
    let learned = Learned::of(patch);
    let varied = vary(original, drums, amount, seed, tonality, &learned).map_err(refusal)?;
    let text = match word(args, "mode")? {
        None | Some("replace") => varied.trim().to_owned(),
        Some("append") => followed(original, &varied, drums, tonality)
            .ok_or("ce texte et sa variation ne se mettent pas à la suite l'un de l'autre")?,
        Some(other) => return Err(format!("« mode » inconnu : {other}. replace ou append")),
    };
    let mut report = json!({
        "what": "variation",
        "section": section,
        "into": into,
        "original": original.trim(),
        "text": text,
    });
    let mut changes = Vec::new();
    if apply {
        let program = section_written(&program, into, &text);
        changes = write(patch, &key, program.clone())?;
        report["program"] = json!(program);
    }
    Ok((report, changes))
}

/// Les pistes d'un morceau entier : ce que tire « Composer ».
fn song(
    editor: &mut PatchEditor,
    patch: &mut Patch,
    args: &Value,
    seed: u64,
    apply: bool,
) -> Result<(Value, Vec<Change>), String> {
    let styles = || {
        let ids: Vec<&str> = Style::ALL.iter().map(|style| style.id()).collect();
        ids.join(", ")
    };
    let style = word(args, "style")?.ok_or_else(|| format!("« style » manquant : {}", styles()))?;
    let style = Style::named(style)
        .ok_or_else(|| format!("« style » inconnu : {style}. Les styles : {}", styles()))?;
    let mut plan = Plan::new(style);
    plan.seed = seed;
    plan.density = amount(args, "density", plan.density)?;
    plan.surprise = amount(args, "surprise", plan.surprise)?;
    match &args["voices"] {
        Value::Null => {}
        Value::Array(names) => {
            let mut voices = [false; 5];
            for name in names {
                let voice = name
                    .as_str()
                    .and_then(Voice::named)
                    .ok_or("« voices » : des voix parmi bass, chords, arpeggio, melody et drums")?;
                let rank = Voice::ALL.iter().position(|other| *other == voice);
                voices[rank.unwrap_or_default()] = true;
            }
            plan.voices = voices;
        }
        _ => return Err("« voices » : une liste de voix".to_owned()),
    }
    let composed = compose(patch, &plan);
    if composed.tracks.is_empty() {
        return Err(format!(
            "rien à écrire : le style « {} » n'a aucune des voix demandées",
            style.label()
        ));
    }
    let tracks: Vec<Value> = composed
        .tracks
        .iter()
        .map(|track| {
            let plays = composed.sections.iter().zip(&track.plays);
            let plays: Vec<&str> = plays
                .filter(|(_, plays)| **plays)
                .map(|((name, _), _)| name.as_str())
                .collect();
            json!({
                "voice": track.voice.id(),
                "name": track.title,
                "kind": track.voice.module().id(),
                "sound": track.sound_name(),
                "plays_in": plays,
                "text": track.text,
            })
        })
        .collect();
    let sections: Vec<Value> = composed
        .sections
        .iter()
        .map(|(name, role)| json!({ "section": name, "role": role.label() }))
        .collect();
    let mut report = json!({
        "what": "song",
        "style": style.id(),
        // Ce que le style donne au morceau quand il n'en a pas.
        "form": composed.form,
        "chords": composed.chords,
        "sections": sections,
        "tracks": tracks,
    });
    let mut changes = Vec::new();
    if apply {
        // L'écriture ne laisse rien à moitié fait : elle est d'abord essayée.
        composed
            .write(&mut patch.clone())
            .map_err(|error| format!("composition impossible : {error}"))?;
        let before: Vec<NodeId> = patch.nodes().iter().map(|node| node.id).collect();
        changes = editor.keep_composition(&plan, patch);
        let added = patch.nodes().iter().map(|node| node.id.0);
        let added: Vec<u64> = added.filter(|id| !before.contains(&NodeId(*id))).collect();
        report["modules"] = json!(added);
    }
    Ok((report, changes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un motif relié à un instrument, des percussions et un module de
    /// phrases, dans un morceau en deux sections.
    fn song_patch() -> (Patch, NodeId, NodeId, NodeId) {
        let mut patch = Patch::new();
        patch.set_form("A@4 B@4 A".to_owned()).unwrap();
        patch
            .set_chords("A: C Am F G\nB: F G C@2".to_owned())
            .unwrap();
        let motif = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        let drums = patch.add_node(ModuleKind::Percussion, [0.0, 300.0]);
        let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 600.0]);
        patch
            .set_program(motif, "A: c4 e4 g4 e4\nB: f4 a4 g4 ~".to_owned())
            .unwrap();
        patch
            .set_program(phrases, "theme: c4 e4 g4 e4".to_owned())
            .unwrap();
        (patch, motif, drums, phrases)
    }

    fn ask(patch: &mut Patch, args: Value) -> Result<(Value, Vec<Change>), String> {
        let dir = std::env::temp_dir().join(format!("ear-app-tests-{}", std::process::id()));
        let mut editor = PatchEditor::new(patch, dir);
        let (text, changes) = remote_generate(&mut editor, patch, &args)?;
        Ok((serde_json::from_str(&text).unwrap(), changes))
    }

    #[test]
    fn a_voice_is_proposed_and_written_only_on_demand() {
        let (mut patch, motif, drums, _) = song_patch();
        let before = patch.clone();
        let (reply, changes) = ask(
            &mut patch,
            json!({ "what": "bass", "section": "B", "seed": 7 }),
        )
        .unwrap();
        assert_eq!(reply["what"], "bass");
        assert_eq!(reply["seed"], 7);
        assert_eq!(reply["bars"], 4);
        assert_eq!(reply["applied"], false);
        let text = reply["text"].as_str().unwrap().to_owned();
        assert!(text.contains('°'), "{text}");
        assert!(changes.is_empty());
        assert_eq!(patch, before);
        // La même graine redonne le même texte, écrit cette fois dans la
        // section, sans toucher à l'autre.
        let (reply, changes) = ask(
            &mut patch,
            json!({ "what": "bass", "section": "B", "seed": 7, "node": motif.0, "apply": true }),
        )
        .unwrap();
        assert_eq!(reply["text"], text.as_str());
        assert_eq!(changes, vec![Change::Structure]);
        let program = patch.node(motif).unwrap().program().to_owned();
        assert_eq!(reply["program"], program.as_str());
        assert!(program.starts_with("A: c4 e4 g4 e4\nB:"), "{program}");
        assert!(program.ends_with(&text), "{program}");
        // Sans graine, elle est tirée et redonnée.
        let (reply, _) = ask(&mut patch, json!({ "what": "Batterie" })).unwrap();
        assert_eq!(reply["what"], "drums");
        assert!(reply["seed"].as_u64().is_some());
        assert!(reply["text"].as_str().unwrap().contains("bd"));
        // Une batterie s'écrit dans des percussions, le reste dans un motif.
        let wrong = json!({ "what": "drums", "node": motif.0, "apply": true });
        assert!(ask(&mut patch, wrong).unwrap_err().contains("Percussions"));
        let wrong = json!({ "what": "melody", "node": drums.0 });
        assert!(ask(&mut patch, wrong).unwrap_err().contains("Motif"));
        let (_, changes) = ask(
            &mut patch,
            json!({ "what": "drums", "node": drums.0, "apply": true, "density": 0.9 }),
        )
        .unwrap();
        assert_eq!(changes, vec![Change::Structure]);
        assert!(patch.node(drums).unwrap().program().contains("bd"));
    }

    #[test]
    fn what_cannot_be_generated_is_refused_with_the_reason() {
        let (mut patch, motif, drums, _) = song_patch();
        let before = patch.clone();
        for (args, reason) in [
            (json!({}), "« what » manquant"),
            (json!({ "what": "piano" }), "« what » inconnu"),
            (
                json!({ "what": "bass", "section": "pont" }),
                "elle a : A, B",
            ),
            (json!({ "what": "bass", "apply": true }), "« node »"),
            (json!({ "what": "bass", "density": "fort" }), "« density »"),
            (json!({ "what": "bass", "seed": -1 }), "« seed »"),
            (json!({ "what": "bass", "node": 99 }), "pas de module 99"),
            (json!({ "what": "variation" }), "« node » manquant"),
            (
                json!({ "what": "variation", "node": motif.0, "section": "fin" }),
                "elle a : A, B",
            ),
            (
                json!({ "what": "variation", "node": drums.0, "section": "A" }),
                "pas de texte pour la section « A »",
            ),
            (
                json!({ "what": "variation", "node": motif.0, "section": "A", "mode": "x" }),
                "« mode » inconnu",
            ),
            (json!({ "what": "song" }), "« style » manquant"),
            (
                json!({ "what": "song", "style": "valse" }),
                "« style » inconnu",
            ),
            (
                json!({ "what": "song", "style": "pop", "voices": ["piano"] }),
                "« voices »",
            ),
        ] {
            let error = ask(&mut patch, args.clone()).unwrap_err();
            assert!(error.contains(reason), "{args} : {error}");
        }
        assert_eq!(patch, before);
        // Sans forme, une section n'a pas de sens.
        let mut bare = Patch::new();
        let error = ask(&mut bare, json!({ "what": "bass", "section": "A" })).unwrap_err();
        assert!(error.contains("pas de forme"), "{error}");
    }

    #[test]
    fn a_text_is_varied_in_place_after_itself_or_under_another_name() {
        let (mut patch, motif, _, phrases) = song_patch();
        let args = json!({
            "what": "variation", "node": motif.0, "section": "A", "seed": 3,
            "ornaments": 0.8, "rhythm": 0.8, "notes": 0.8,
        });
        let (reply, changes) = ask(&mut patch, args.clone()).unwrap();
        assert_eq!(reply["original"], "c4 e4 g4 e4");
        let varied = reply["text"].as_str().unwrap().to_owned();
        assert_ne!(varied, "c4 e4 g4 e4");
        assert!(changes.is_empty());
        // Écrite à la place du texte de la section.
        let mut applied = args.clone();
        applied["apply"] = json!(true);
        let mut replaced = patch.clone();
        ask(&mut replaced, applied.clone()).unwrap();
        assert_eq!(
            replaced.node(motif).unwrap().program(),
            format!("A: {varied}\nB: f4 a4 g4 ~")
        );
        // À la suite : le texte, puis sa variation, à tour de rôle.
        applied["mode"] = json!("append");
        let mut both = patch.clone();
        let (reply, _) = ask(&mut both, applied.clone()).unwrap();
        let text = reply["text"].as_str().unwrap();
        assert!(
            text.starts_with('<') && text.contains("c4 e4 g4 e4"),
            "{text}"
        );
        assert!(both.node(motif).unwrap().program().starts_with("A: <"));
        // Dans une autre section : le couplet varié devient le refrain.
        applied["mode"] = json!("replace");
        applied["into"] = json!("B");
        let mut other = patch.clone();
        ask(&mut other, applied).unwrap();
        assert_eq!(
            other.node(motif).unwrap().program(),
            format!("A: c4 e4 g4 e4\nB: {varied}")
        );
        // Une phrase variée sous un autre nom : une nouvelle phrase.
        let args = json!({
            "what": "variation", "node": phrases.0, "section": "theme", "into": "theme2",
            "seed": 3, "notes": 0.9, "apply": true,
        });
        let (reply, _) = ask(&mut patch, args).unwrap();
        let varied = reply["text"].as_str().unwrap();
        assert_eq!(
            patch.node(phrases).unwrap().program(),
            format!("theme: c4 e4 g4 e4\ntheme2: {varied}")
        );
        let error = ask(
            &mut patch,
            json!({ "what": "variation", "node": phrases.0 }),
        );
        assert!(error.unwrap_err().contains("nom de la phrase"));
    }

    #[test]
    fn a_whole_song_is_composed_read_and_written_on_demand() {
        let mut patch = Patch::new();
        let args = json!({
            "what": "song", "style": "Ballade", "seed": 11, "voices": ["drums", "bass", "melody"],
        });
        let (reply, changes) = ask(&mut patch, args.clone()).unwrap();
        assert!(changes.is_empty());
        assert!(patch.nodes().is_empty());
        assert_eq!(reply["style"], "ballad");
        // Le morceau n'a ni forme ni grille : celles du style sont dites.
        assert!(reply["form"].as_str().unwrap().starts_with("intro@4"));
        assert!(reply["chords"].as_str().unwrap().contains("refrain:"));
        assert_eq!(reply["sections"][0]["role"], "introduction");
        let tracks = reply["tracks"].as_array().unwrap();
        let voices: Vec<&str> = tracks
            .iter()
            .map(|t| t["voice"].as_str().unwrap())
            .collect();
        assert_eq!(voices, ["drums", "bass", "melody"]);
        assert_eq!(tracks[0]["kind"], "percussion");
        assert!(
            !tracks[0]["plays_in"]
                .as_array()
                .unwrap()
                .contains(&json!("intro"))
        );
        assert!(
            tracks[1]["plays_in"]
                .as_array()
                .unwrap()
                .contains(&json!("intro"))
        );
        // Écrit : les pistes, leurs instruments, le mixeur et la sortie.
        let mut applied = args;
        applied["apply"] = json!(true);
        let (written, changes) = ask(&mut patch, applied).unwrap();
        assert_eq!(written["tracks"], reply["tracks"]);
        assert!(!changes.is_empty());
        assert_eq!(patch.form_text(), reply["form"].as_str().unwrap());
        let added = written["modules"].as_array().unwrap();
        assert_eq!(added.len(), patch.nodes().len());
        let kinds = |kind| patch.nodes().iter().filter(|n| n.kind == kind).count();
        assert_eq!(kinds(ModuleKind::Percussion), 1);
        assert_eq!(kinds(ModuleKind::Pattern), 2);
        assert_eq!(kinds(ModuleKind::Instrument), 2);
        assert_eq!(kinds(ModuleKind::Output), 1);
        // Un style sans la voix demandée ne laisse rien à écrire.
        let none = json!({ "what": "song", "style": "ambient", "voices": [] });
        assert!(ask(&mut patch, none).unwrap_err().contains("rien à écrire"));
    }
}
