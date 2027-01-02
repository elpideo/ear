//! Serveur MCP d'Ear : il donne à un assistant (Claude, par exemple) des
//! outils pour piloter l'application Ear ouverte — lire et modifier le
//! patch, écrire des motifs, lancer la lecture, régler le tempo et la
//! boucle.
//!
//! Il parle MCP (JSON-RPC, une ligne par message) sur son entrée et sa
//! sortie standard, et relaie chaque appel d'outil à Ear par la connexion
//! locale qu'ouvre l'application (`ear.sock`, dans le dossier des données
//! d'Ear). Ear doit donc être lancé.
//!
//! Pour l'ajouter à Claude Code :
//!
//! ```text
//! claude mcp add ear -- /chemin/vers/target/release/ear-mcp
//! ```

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

/// Version du protocole MCP proposée quand le client n'en demande pas.
const PROTOCOL_VERSION: &str = "2025-06-18";

const INSTRUCTIONS: &str = "Ear est un environnement sonore modulaire : des modules \
(oscillateurs, filtres, enveloppes, séquenceurs, « Motif »…) reliés par des câbles. Ces outils \
pilotent l'application Ear ouverte. Commencez par ear_get_patch pour voir le patch (son script \
et ses modules avec leurs identifiants), et ear_describe_modules pour les types de modules, \
leurs ports, leurs réglages et la mini-notation du Motif. Les modifications s'annulent dans Ear \
(Annuler). Une mesure dure ce que dit le chiffrage du morceau (4/4 sans autre réglage, voir ear_transport) ; un cycle de Motif dure une mesure. \
Les modules qui jouent (motif, percussions, piano roll, séquenceur, bande son, micro, son, enregistreur) \
ont deux façons de jouer, par leur réglage « cued » : 0, « En boucle » (ou « Une fois » pour une bande \
sans son réglage « loop ») ; 1, « À la demande », où ils attendent un départ. Mettre leur réglage \
« start » à 1 donne le départ, à 0 le retire ; les départs écrits d'avance se posent par ear_tracks. \
Les modules « Texte » (commentaire) et « Image » ne s'écrivent que par ear_set_patch. \
ear_generate tire un point de départ tout écrit, à retoucher ensuite : une basse, des accords, un \
arpège, une mélodie ou une batterie pour une section, une variation d'un texte déjà écrit, ou \
les pistes d'un morceau entier dans un style. La forme, la tonalité et la grille d'accords du \
morceau se lisent par ear_status.";

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => handle(&message, &mut Ear),
            Err(error) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("JSON illisible : {error}") },
            })),
        };
        if let Some(reply) = reply {
            if writeln!(stdout, "{reply}").is_err() {
                break;
            }
            let _ = stdout.flush();
        }
    }
}

/// Répond à un message JSON-RPC ; `None` pour une notification.
fn handle(message: &Value, ear: &mut impl Link) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = message.get("params").cloned().unwrap_or(json!({}));
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => Ok(json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "ear", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let (text, failed) = match tool_target(name) {
                Some(tool) => match ear.call(tool, &args) {
                    Ok(text) => (text, false),
                    Err(error) => (error, true),
                },
                None => (format!("outil inconnu : {name}"), true),
            };
            Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "isError": failed,
            }))
        }
        method => Err(json!({ "code": -32601, "message": format!("méthode inconnue : {method}") })),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    })
}

/// Nom de la demande faite à Ear pour l'outil MCP `name`.
fn tool_target(name: &str) -> Option<&'static str> {
    Some(match name {
        "ear_status" => "status",
        "ear_get_patch" => "get_patch",
        "ear_set_patch" => "set_patch",
        "ear_set_param" => "set_param",
        "ear_set_program" => "set_program",
        "ear_transport" => "transport",
        "ear_describe_modules" => "describe_modules",
        "ear_tracks" => "tracks",
        "ear_export" => "export",
        "ear_generate" => "generate",
        _ => return None,
    })
}

/// Outils proposés à l'assistant.
fn tools() -> Value {
    let node = json!({
        "type": ["integer", "array"],
        "items": { "type": "integer" },
        "description": "Le module : son identifiant dans le patch principal (champ « id » de ear_get_patch), ou, pour un module rangé dans un groupe de modules, son champ « node » (les groupes à ouvrir, puis le module).",
    });
    json!([
        {
            "name": "ear_status",
            "description": "État d'Ear : projet, lecture en cours, tempo, chiffrage de mesure, position de lecture (en temps), boucle, forme du morceau, sortie audio, claviers MIDI, nombre de groupes de pistes, pistes dont le bouton de la « Box » est allumé, et export (en cours, et ce qu'Ear a dit du dernier).",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "ear_get_patch",
            "description": "Patch affiché : son script (le format texte d'Ear, modifiable puis renvoyé par ear_set_patch) et la liste de ses modules (id, type, nom, réglages, programme). Un groupe de modules donne aussi les siens dans « modules », chacun avec le champ « node » qui le désigne auprès de ear_set_param et de ear_set_program.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "ear_set_patch",
            "description": "Remplace tout le patch par celui que décrit un script (même format que ear_get_patch : `nom = type(réglage=valeur, program=\"…\", label=\"…\") @ x, y`, puis `a.sortie -> b.entrée`). La boucle de lecture, la forme, les groupes de pistes et la « Box » sont gardés : une piste se retrouve au nom que son module porte dans le script de ear_get_patch (« pattern2 »…), donc garder ces noms ; un module retiré emporte sa piste. Les réglages en texte (label, program, cues, sample, text, image…) sont décrits par ear_describe_modules. Annulable dans Ear.",
            "inputSchema": {
                "type": "object",
                "properties": { "script": { "type": "string", "description": "Script complet du patch." } },
                "required": ["script"],
            },
        },
        {
            "name": "ear_set_param",
            "description": "Règle un réglage d'un module, y compris dans un groupe de modules (identifiants des réglages : ear_describe_modules). La valeur est ramenée dans ses limites ; la valeur retenue est renvoyée. Pour un module qui joue : « cued » (0 en boucle, 1 à la demande), « start » (1 donne le départ, 0 le retire) et « grain » (la division où le départ prend effet).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node": node,
                    "param": { "type": "string", "description": "Identifiant du réglage, par exemple « cutoff »." },
                    "value": { "type": "number" },
                },
                "required": ["node", "param", "value"],
            },
        },
        {
            "name": "ear_set_program",
            "description": "Remplace le texte d'un module à programme : « Motif » (mini-notation de Strudel, par exemple « <c3 e3> [g3 b3]:v0.6 » ; « :x », « :y », « :z » de -1 à 1 vers les sorties « x », « y », « z » ; variations pendant la note : « :b(0..2) » hauteur en demi-tons, « :vib(0.3,6,0.25) » vibrato (amplitude, ondulations par seconde, retard en secondes), « :vol(0.5..1) » vers la sortie « volume » (à câbler sur la prise « cv » d'un VCA), « :pan(-1..1) » vers la sortie « pan » (prise « pan » d'un Panoramique) ; sur un groupe la forme le couvre entier ; degrés de la tonalité du morceau en chiffres romains : « I III V », « bVII », « V-12 » une octave plus bas ; notes de l'accord que la grille donne à cet endroit : « °1 » fondamentale, « °3 » tierce, « °5 » quinte, « °7 », « °1-12 », et « ° » seul pour l'accord entier — tonalité et grille se règlent par ear_transport), « Percussions » (même notation avec bd sd rim cp hh oh lt mt ht cr rd cb sh tb, par exemple « bd sd, hh*8:v0.6 » ; « :3 » : variante, « :d0.5 » : résonance), « Phrases » (des suites nommées, une ligne « nom: » par phrase, par exemple « theme: c4 e4 g4 » ; un Motif ou des Percussions l'appellent par « $theme », « $theme+12 » pour la transposer, « $theme*2 »…), « Tempo » ou « Courbe ». Un texte invalide est refusé avec l'erreur. Les mesures où un module part (ses départs) ne sont pas dans ce texte : voir ear_tracks.",
            "inputSchema": {
                "type": "object",
                "properties": { "node": node, "text": { "type": "string" } },
                "required": ["node", "text"],
            },
        },
        {
            "name": "ear_transport",
            "description": "Lance ou arrête la lecture, règle le tempo (bpm), le chiffrage de mesure, la boucle de lecture (en mesures, comptées à partir de 1, fin comprise ; « whole_song » : tout le morceau ; sans boucle, la lecture s'arrête à la fin du morceau), la forme du morceau, sa tonalité, sa grille d'accords et la mesure d'où part la lecture. Seuls les champs donnés changent.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playing": { "type": "boolean" },
                    "tempo": { "type": "number", "description": "Battements par minute, à la noire." },
                    "signature": { "type": "string", "description": "Chiffrage de mesure, par exemple « 3/4 » ou « 6/8 » : de 1 à 32 temps, valant une ronde (1), une blanche (2), une noire (4), une croche (8) ou une double croche (16). Un cycle de motif dure une mesure." },
                    "form": { "type": "string", "description": "Forme du morceau : ses sections dans l'ordre, avec leur longueur en mesures, par exemple « intro@4 A@8 A B@8 A!2 ». Dans un module « pattern » ou « percussion », une ligne « A: » ouvre ce que le module joue dans la section A. Vide : pas de forme." },
                    "key": { "type": "string", "description": "Tonalité du morceau, par exemple « C », « F#m », « Bb » ou « la mineur ». Ce qui est écrit en degrés la suit : dans un motif « I », « V », « bVII » ; dans la grille « I vi IV V »." },
                    "chords": { "type": "string", "description": "Grille d'accords du morceau, un accord par mesure, par exemple « C Am F G7 ». Accords par leur nom (« C », « F#m7 », « Bb », « C/E ») ou par leur degré dans la tonalité (« I », « vi », « V7 », « bVII » ; en minuscules : mineur). « [F G] » : deux accords dans une mesure ; « C@2 » ou « C _ » : deux mesures ; « C!4 » : quatre fois ; « ~ » : pas d'accord. Une ligne « A: » ouvre la grille de la section A, qui tourne jusqu'à la fin de la section ; sans forme, la grille tourne en boucle. Dans un module « pattern », « °1 », « °3 », « °5 » jouent la fondamentale, la tierce et la quinte de l'accord du moment, « ° » l'accord entier. Vide : pas de grille." },
                    "bar": { "type": "integer", "minimum": 1, "description": "Mesure où placer la lecture ; elle repartira de là." },
                    "loop": {
                        "type": "object",
                        "properties": {
                            "enabled": { "type": "boolean" },
                            "whole_song": { "type": "boolean" },
                            "start_bar": { "type": "integer", "minimum": 1 },
                            "end_bar": { "type": "integer", "minimum": 1 },
                        },
                    },
                },
            },
        },
        {
            "name": "ear_tracks",
            "description": "Pistes du morceau (les modules qui jouent : motif, percussions, piano roll, séquenceur, bande son), groupes de pistes et boutons de la « Box ». Sans « action » : la liste des pistes (track, nom, groupe, attend son départ, départs, bouton allumé, coupée) et des groupes (group, nom, pistes, départs, bouton allumé) ; elle est aussi renvoyée après chaque action. Un départ lance une piste au début d'une mesure ; elle joue son texte une fois, et le reprend tant que le départ est encore donné. Une piste groupée ou lancée passe « À la demande » (« cued » à 1, « waits_for_cue » dans la liste) au lieu de tourner « En boucle ». Actions : « group » (réunit « tracks » dans un nouveau groupe, nommé « name » si donné ; pas de groupe dans un groupe), « add » (ajoute « track » à « group »), « ungroup » (sort « track » de son groupe), « dissolve » (défait « group », ses pistes restent), « rename » (« group », « name »), « cues » (pose les départs « cues » de « group », ou de « track »), « launch » (allume ou éteint, selon « on », le bouton de la « Box » de « group » ou d'une « track » sans groupe : allumé, les pistes partent à la prochaine mesure et reprennent ; éteint, elles s'arrêtent à la prochaine mesure). Annulable dans Ear.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["group", "add", "ungroup", "dissolve", "rename", "cues", "launch"] },
                    "track": { "description": "Une piste : le champ « track » de la liste (les groupes de modules à traverser, puis le module), ou l'identifiant d'un module du patch principal.", "type": ["integer", "array"], "items": { "type": "integer" } },
                    "tracks": { "type": "array", "description": "Des pistes, pour « group ».", "items": { "type": ["integer", "array"], "items": { "type": "integer" } } },
                    "group": { "type": "integer", "description": "Numéro d'un groupe (champ « group » de la liste)." },
                    "name": { "type": "string", "description": "Nom du groupe." },
                    "cues": { "type": "string", "description": "Mesures où le départ est donné, comptées de 1, seules ou en suites : « 1 5-12 17 ». Plus fin : « 3.2 » est le temps 2 de la mesure 3, « 3.2.4 » son dernier quart, « 3.2-3.4 » une suite de temps. Vide : aucun." },
                    "on": { "type": "boolean", "description": "Pour « launch » : allumer (true) ou éteindre (false)." },
                },
            },
        },
        {
            "name": "ear_export",
            "description": "Écrit dans un fichier ce qui arrive aux modules « Sortie », d'un bout à l'autre du morceau, sans le faire entendre : WAV, MP3 (256 kbit/s) ou Ogg Vorbis, selon l'extension de « file ». Ce qu'on joue au clavier n'y est pas ; sans forme ni source de notes, l'export dure trente secondes. Le rendu prend quelques secondes et se poursuit après la réponse : ear_status dit quand il est fini (« export »).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "Chemin complet du fichier, finissant par .wav, .mp3 ou .ogg ; son dossier doit exister." },
                    "surround": { "type": "boolean", "description": "Écrire les six canaux de la « Sortie 5.1 » (WAV seulement) au lieu de la stéréo." },
                    "overwrite": { "type": "boolean", "description": "Remplacer le fichier s'il existe ; sans cela, l'export est refusé." },
                },
                "required": ["file"],
            },
        },
        {
            "name": "ear_generate",
            "description": "Tire un texte tout écrit, comme les boutons « Proposer », « Varier » et « Composer » d'Ear. Rien n'est caché : le résultat est un texte ordinaire de Motif ou de Percussions, renvoyé dans « text », à lire, à retoucher et à écrire par ear_set_program, ou écrit d'office avec « apply ». « what » dit quoi tirer. Une voix : « bass », « chords », « arpeggio », « melody » (pour un module pattern) ou « drums » (pour un module percussion), écrite pour la section « section » du morceau (sans elle : pour le début du morceau, sur la longueur de la grille) ; la basse, les accords et l'arpège sont écrits en degrés de l'accord (« °1 », « ° ») et suivent la grille, la mélodie est écrite dans la tonalité, sur les accords de sa section. « variation » : une autre version du texte du module « node » (pattern, percussion ou phrases), celui de sa section ou de sa phrase « section » ; seuls les pas touchés changent. « song » : les pistes d'un morceau entier dans un « style », d'après sa forme et sa grille (celles du style, renvoyées dans « form » et « chords », quand le morceau n'en a pas) ; chaque piste est écrite section par section d'après le rôle de la section, lu dans son nom (intro, couplet ou A, refrain ou B, pont ou C, fin). Une même graine « seed » redonne le même tirage ; sans elle, une graine est tirée, et renvoyée. Sans « apply », rien ne change dans le morceau. Avec « apply » : une voix ou une variation remplace, dans « node », le texte de la section (une section que le module n'a pas encore est ajoutée ; le reste de son texte ne bouge pas) ; un morceau ajoute au patch un Motif et son Instrument par piste, des Percussions pour la batterie, un Mixeur et un Vu-mètre vers la sortie, et donne au morceau la forme et la grille du style s'il n'en a pas. Annulable dans Ear. La forme, la tonalité et la grille se lisent par ear_status et se règlent par ear_transport.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "what": { "type": "string", "enum": ["bass", "chords", "arpeggio", "melody", "drums", "variation", "song"], "description": "Ce qu'il faut tirer : une voix, une variation ou un morceau entier." },
                    "node": node,
                    "section": { "type": "string", "description": "Section du morceau (un nom de sa forme) pour laquelle écrire une voix ; pour une variation, la section du module dont varier le texte ou, dans un module « phrases », le nom de la phrase. Sans elle : le texte que le module joue hors de ses sections." },
                    "into": { "type": "string", "description": "Pour une variation : la section (ou la phrase) où l'écrire, si ce n'est pas celle d'où elle vient. Varier « A » vers « B » fait du refrain une variante du couplet ; varier la phrase « theme » vers « theme2 » écrit une nouvelle phrase, que les motifs appellent par « $theme2 »." },
                    "mode": { "type": "string", "enum": ["replace", "append"], "description": "Pour une variation : « replace » (sans autre choix) rend la variation seule ; « append » rend le texte et sa variation, qui jouent à tour de rôle (« <[texte] [variation]> »)." },
                    "apply": { "type": "boolean", "description": "Écrire le résultat dans le morceau. Sans cela, il est seulement renvoyé." },
                    "seed": { "type": "integer", "minimum": 0, "description": "Graine du tirage : la même redonne le même texte, une autre en donne un autre." },
                    "density": { "type": "number", "minimum": 0, "maximum": 1, "description": "Voix et morceau : peu de notes (0) ou beaucoup (1). 0.5 sans autre réglage." },
                    "range": { "type": "number", "minimum": 0, "maximum": 1, "description": "Voix : des notes resserrées (0) ou étalées (1) ; pour la batterie, de la grosse caisse seule à la batterie entière. 0.5 sans autre réglage." },
                    "motion": { "type": "number", "minimum": 0, "maximum": 1, "description": "Voix : des notes tenues et voisines (0), ou détachées et qui sautent (1). 0.5 sans autre réglage." },
                    "surprise": { "type": "number", "minimum": 0, "maximum": 1, "description": "Voix et morceau : contretemps, notes inattendues, mesures qui diffèrent. 0.3 sans autre réglage pour une voix, 0.5 pour un morceau." },
                    "ornaments": { "type": "number", "minimum": 0, "maximum": 1, "description": "Variation : notes de passage, broderies, notes redites ; pour des percussions, coups doublés et notes fantômes. 0.3 sans autre réglage." },
                    "rhythm": { "type": "number", "minimum": 0, "maximum": 1, "description": "Variation : notes déplacées, tenues, pointées, ou remplacées par un silence. 0.3 sans autre réglage." },
                    "notes": { "type": "number", "minimum": 0, "maximum": 1, "description": "Variation : hauteurs retirées de proche en proche, à la manière des motifs du morceau ; la première note reste. Sans effet sur des percussions. 0.3 sans autre réglage." },
                    "style": { "type": "string", "enum": ["ballad", "pop", "rock", "funk", "electro", "ambient"], "description": "Pour « song » : l'ensemble qui joue et sa façon de jouer." },
                    "voices": { "type": "array", "items": { "type": "string", "enum": ["bass", "chords", "arpeggio", "melody", "drums"] }, "description": "Pour « song » : les voix à écrire. Sans cette liste, toutes celles du style." },
                },
                "required": ["what"],
            },
        },
        {
            "name": "ear_describe_modules",
            "description": "Documentation des types de modules : rôle, branchement, ports, réglages (limites, défaut) et règles d'écriture des modules à programme. Sans « kind », tous les types.",
            "inputSchema": {
                "type": "object",
                "properties": { "kind": { "type": "string", "description": "Identifiant d'un type, par exemple « pattern »." } },
            },
        },
    ])
}

/// Liaison avec Ear.
trait Link {
    fn call(&mut self, tool: &str, args: &Value) -> Result<String, String>;
}

/// Connexion à l'application Ear ouverte, rouverte à chaque appel.
#[derive(Default)]
struct Ear;

/// Connexion locale qu'ouvre Ear : `ear.sock` dans le dossier des données
/// d'Ear, ou, si ce chemin est trop long pour macOS (104 octets), dans le
/// dossier temporaire de l'utilisateur. Même règle dans `ear-mcp`.
fn socket_path() -> PathBuf {
    let data = dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Ear")
        .join("ear.sock");
    if data.as_os_str().len() < 100 {
        data
    } else {
        std::env::temp_dir().join("ear.sock")
    }
}

impl Link for Ear {
    fn call(&mut self, tool: &str, args: &Value) -> Result<String, String> {
        let not_running =
            |_| "Ear n'est pas ouvert : lancez l'application, puis réessayez.".to_owned();
        let mut stream = UnixStream::connect(socket_path()).map_err(not_running)?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
        let request = json!({ "tool": tool, "args": args });
        writeln!(stream, "{request}").map_err(|e| format!("envoi impossible : {e}"))?;
        let mut line = String::new();
        BufReader::new(stream)
            .read_line(&mut line)
            .map_err(|e| format!("pas de réponse d'Ear : {e}"))?;
        let reply: Value =
            serde_json::from_str(&line).map_err(|e| format!("réponse illisible : {e}"))?;
        if reply["ok"].as_bool() == Some(true) {
            Ok(reply["text"].as_str().unwrap_or_default().to_owned())
        } else {
            Err(reply["error"]
                .as_str()
                .unwrap_or("erreur inconnue")
                .to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ear simulé : renvoie la demande reçue.
    struct Echo;

    impl Link for Echo {
        fn call(&mut self, tool: &str, args: &Value) -> Result<String, String> {
            match tool {
                "set_program" => Err("motif refusé".to_owned()),
                _ => Ok(format!("{tool} {args}")),
            }
        }
    }

    fn ask(message: Value) -> Option<Value> {
        handle(&message, &mut Echo)
    }

    #[test]
    fn the_server_introduces_itself_and_lists_its_tools() {
        let reply = ask(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2024-11-05", "capabilities": {} },
        }))
        .unwrap();
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(reply["result"]["serverInfo"]["name"], "ear");
        // Une notification n'a pas de réponse.
        assert_eq!(
            ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })),
            None
        );
        let reply = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let tools = reply["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 10);
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            assert!(tool_target(name).is_some(), "{name}");
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }

    #[test]
    fn a_tool_call_is_relayed_to_ear() {
        let reply = ask(json!({
            "jsonrpc": "2.0", "id": "a", "method": "tools/call",
            "params": { "name": "ear_transport", "arguments": { "playing": true } },
        }))
        .unwrap();
        assert_eq!(reply["result"]["isError"], false);
        assert_eq!(
            reply["result"]["content"][0]["text"],
            r#"transport {"playing":true}"#
        );
        // Une erreur d'Ear est rendue comme résultat en erreur.
        let reply = ask(json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "ear_set_program", "arguments": {} },
        }))
        .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(reply["result"]["content"][0]["text"], "motif refusé");
        let reply = ask(json!({ "jsonrpc": "2.0", "id": 4, "method": "inconnue" })).unwrap();
        assert_eq!(reply["error"]["code"], -32601);
    }
}
