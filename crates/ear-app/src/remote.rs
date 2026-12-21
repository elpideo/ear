//! Pilotage à distance : le serveur MCP `ear-mcp` et le plugin Stream Deck
//! (`streamdeck/`) envoient leurs demandes à l'application ouverte par une
//! connexion locale (un fichier `ear.sock` dans le dossier des données
//! d'Ear, réservé à l'utilisateur). Chaque
//! demande est une ligne JSON `{"tool": …, "args": {…}}` ; la réponse, une
//! ligne `{"ok": true, "text": …}` ou `{"ok": false, "error": …}`.
//!
//! Les demandes sont traitées par le fil de l'interface, entre deux images :
//! elles touchent au patch comme un geste dans l'éditeur, et s'annulent de
//! même.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::{Value, json};

/// Une demande, et où envoyer sa réponse.
pub struct Request {
    pub tool: String,
    pub args: Value,
    reply: Sender<Result<String, String>>,
}

impl Request {
    pub fn answer(self, result: Result<String, String>) {
        let _ = self.reply.send(result);
    }
}

/// Demandes arrivées, à traiter par l'interface.
pub struct Remote {
    requests: Receiver<Request>,
    path: PathBuf,
}

impl Remote {
    /// Demandes en attente.
    pub fn pending(&self) -> impl Iterator<Item = Request> + '_ {
        self.requests.try_iter()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Ouvre la connexion locale à `path`. `None` si une autre instance d'Ear
/// l'occupe déjà, ou si elle ne peut pas être créée.
pub fn listen(path: &Path) -> Option<Remote> {
    if path.exists() {
        // Une instance qui répond la garde ; sinon, c'est un reste.
        if UnixStream::connect(path).is_ok() {
            return None;
        }
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path).ok()?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    let (sender, requests) = channel();
    std::thread::Builder::new()
        .name("ear-remote".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let sender = sender.clone();
                let _ = std::thread::Builder::new()
                    .name("ear-remote-client".into())
                    .spawn(move || serve(stream, &sender));
            }
        })
        .ok()?;
    Some(Remote {
        requests,
        path: path.to_owned(),
    })
}

/// Sert un client : une réponse par ligne reçue.
fn serve(stream: UnixStream, sender: &Sender<Request>) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else {
            return;
        };
        if line.trim().is_empty() {
            continue;
        }
        let result = match serde_json::from_str::<Value>(&line) {
            Ok(message) => {
                let tool = message["tool"].as_str().unwrap_or_default().to_owned();
                let args = message.get("args").cloned().unwrap_or(json!({}));
                let (reply, answer) = channel();
                if sender.send(Request { tool, args, reply }).is_err() {
                    return;
                }
                // L'interface répond à l'image suivante ; une fenêtre
                // bloquée (boîte de dialogue) peut la retarder.
                answer
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap_or_else(|_| Err("Ear n'a pas répondu à temps".to_owned()))
            }
            Err(error) => Err(format!("demande illisible : {error}")),
        };
        let response = match result {
            Ok(text) => json!({ "ok": true, "text": text }),
            Err(error) => json!({ "ok": false, "error": error }),
        };
        if writeln!(writer, "{response}").is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_gets_the_answer_of_the_interface() {
        let folder = std::env::temp_dir().join(format!("ear-remote-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ear.sock");
        let remote = listen(&path).unwrap();
        // Une seconde instance ne prend pas la place.
        assert!(listen(&path).is_none());
        let client = std::thread::spawn({
            let path = path.clone();
            move || {
                let mut stream = UnixStream::connect(&path).unwrap();
                writeln!(stream, r#"{{"tool": "echo", "args": {{"x": 1}}}}"#).unwrap();
                writeln!(stream, "pas du json").unwrap();
                let mut lines = BufReader::new(stream).lines();
                let first: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                let second: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                (first, second)
            }
        });
        // L'interface traite la demande à sa prochaine image.
        let request = loop {
            if let Some(request) = remote.pending().next() {
                break request;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(request.tool, "echo");
        let x = request.args["x"].clone();
        request.answer(Ok(format!("x = {x}")));
        let (first, second) = client.join().unwrap();
        assert_eq!(first, json!({ "ok": true, "text": "x = 1" }));
        assert_eq!(second["ok"], json!(false));
        drop(remote);
        assert!(!path.exists(), "la connexion est retirée à la fermeture");
        let _ = std::fs::remove_dir_all(folder);
    }
}
