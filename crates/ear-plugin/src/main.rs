//! Version autonome d'Ear.

use cpal::traits::{DeviceTrait, HostTrait};
use nih_plug::prelude::nih_export_standalone_with_args;

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    // nih-plug demande 48000 Hz par défaut et échoue si la sortie tourne à une
    // autre fréquence (un casque Bluetooth à 44100 Hz, par exemple) : sans
    // choix explicite, on reprend la fréquence de la sortie utilisée.
    if !has_sample_rate(&args)
        && let Some(rate) = output_sample_rate(output_device(&args))
    {
        args.push("--sample-rate".to_owned());
        args.push(rate.to_string());
    }
    nih_export_standalone_with_args::<ear_plugin::Ear, _>(args);
}

/// Vrai si la ligne de commande fixe déjà la fréquence d'échantillonnage.
fn has_sample_rate(args: &[String]) -> bool {
    args.iter().skip(1).any(|arg| {
        arg.starts_with("--sample-rate") || (arg.starts_with("-r") && !arg.starts_with("--"))
    })
}

/// Nom de la sortie demandée par `--output-device`, s'il y en a une.
fn output_device(args: &[String]) -> Option<&str> {
    args.iter().enumerate().find_map(|(index, arg)| {
        if arg == "--output-device" {
            args.get(index + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--output-device=")
        }
    })
}

/// Fréquence actuelle de la sortie nommée, ou de la sortie par défaut.
fn output_sample_rate(name: Option<&str>) -> Option<u32> {
    let host = cpal::default_host();
    let device = match name {
        Some(name) => host
            .output_devices()
            .ok()?
            .find(|device| device.name().is_ok_and(|found| found == name))?,
        None => host.default_output_device()?,
    };
    Some(device.default_output_config().ok()?.sample_rate().0)
}
