//! Son 5.1 : panoramique autour de l'auditeur et réduction en stéréo.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

use crate::dsp::{MAX_BLOCK, Smoothed};
use crate::modules::StateVariable;

/// Nombre de canaux du 5.1 : gauche, droite, centre, graves (LFE), arrière
/// gauche, arrière droite. C'est l'ordre des fichiers WAV.
pub const CHANNELS: usize = 6;

const LEFT: usize = 0;
const RIGHT: usize = 1;
const CENTER: usize = 2;
const LFE: usize = 3;
const BACK_LEFT: usize = 4;
const BACK_RIGHT: usize = 5;

/// Tour des haut-parleurs, dans le sens des aiguilles d'une montre : angle en
/// degrés (0 : devant) et canal, aux places recommandées par l'UIT (BS.775).
const CIRCLE: [(f32, usize); 6] = [
    (0.0, CENTER),
    (30.0, RIGHT),
    (110.0, BACK_RIGHT),
    (250.0, BACK_LEFT),
    (330.0, LEFT),
    (360.0, CENTER),
];

/// Nombre de haut-parleurs du tour : tous les canaux, sauf les graves.
const SPEAKERS: f32 = 5.0;

/// Gain de chaque canal pour un son placé à `angle` degrés (positif : à
/// droite). Seuls les deux haut-parleurs voisins jouent, à puissance
/// constante ; `spread` répartit cette puissance, de 0 (un point) à 1 (tous
/// les haut-parleurs à égalité). Les graves restent à zéro.
fn gains(angle: f32, spread: f32) -> [f32; CHANNELS] {
    let mut gains = [0.0; CHANNELS];
    let angle = angle.rem_euclid(360.0);
    for pair in CIRCLE.windows(2) {
        let ((from, a), (to, b)) = (pair[0], pair[1]);
        if angle <= to {
            let (sin, cos) = ((angle - from) / (to - from) * FRAC_PI_2).sin_cos();
            gains[a] = cos;
            gains[b] = sin;
            break;
        }
    }
    if spread > 0.0 {
        for channel in [LEFT, RIGHT, CENTER, BACK_LEFT, BACK_RIGHT] {
            let power = gains[channel] * gains[channel];
            gains[channel] = (power + spread * (1.0 / SPEAKERS - power)).sqrt();
        }
    }
    gains
}

/// Panoramique 5.1 : place un son mono autour de l'auditeur.
#[derive(Clone, Debug)]
pub(crate) struct SurroundPan {
    angle: Smoothed,
    spread: Smoothed,
    lfe: Smoothed,
    /// Passe-bas du canal des graves, en deux étages.
    low: [StateVariable; 2],
    /// Fréquence du passe-bas, adaptée à la fréquence d'échantillonnage.
    low_g: f64,
}

impl SurroundPan {
    /// Le canal des graves ne porte rien au-delà.
    const LFE_HZ: f64 = 120.0;
    /// Amortissement des deux étages d'un filtre de Butterworth d'ordre 4.
    const LFE_DAMPING: [f64; 2] = [1.847_759, 0.765_367];

    pub fn new() -> Self {
        Self {
            angle: Smoothed::new(0.0),
            spread: Smoothed::new(0.0),
            lfe: Smoothed::new(0.0),
            low: Default::default(),
            low_g: 0.0,
        }
    }

    pub fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.angle.set(value),
            1 => self.spread.set(value),
            2 => self.lfe.set(value),
            _ => {}
        }
    }

    pub fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.angle);
        f(&mut self.spread);
        f(&mut self.lfe);
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        let ratio = Self::LFE_HZ / f64::from(sample_rate);
        self.low_g = (std::f64::consts::PI * ratio).tan();
    }

    pub fn adopt(&mut self, old: &Self) {
        self.angle.adopt(&old.angle);
        self.spread.adopt(&old.spread);
        self.lfe.adopt(&old.lfe);
        self.low = old.low;
    }

    pub fn reset(&mut self) {
        self.low = Default::default();
    }

    /// Angle déplacé par l'entrée « Rotation », de -180 à 180 degrés : un
    /// tour complet revient au même endroit.
    pub fn shifted(&self, turn: f32) -> f32 {
        (self.angle.target() + turn * 180.0 + 180.0).rem_euclid(360.0) - 180.0
    }

    /// `turn` déplace le son en plus du réglage : 1 vaut un demi-tour, si
    /// bien que la scie d'un LFO, de -1 à 1, fait un tour complet.
    pub fn process(
        &mut self,
        input: &[f32],
        turn: Option<&[f32]>,
        out: &mut [[f32; MAX_BLOCK]; CHANNELS],
    ) {
        for (i, &x) in input.iter().enumerate() {
            let turn = turn.map_or(0.0, |turn| turn[i] * 180.0);
            let gains = gains(self.angle.next() + turn, self.spread.next());
            for (channel, gain) in out.iter_mut().zip(gains) {
                channel[i] = x * gain;
            }
            let mut low = f64::from(x);
            for (stage, k) in self.low.iter_mut().zip(Self::LFE_DAMPING) {
                low = stage.next(self.low_g, k, low).1 / k;
            }
            out[LFE][i] = low as f32 * self.lfe.next();
        }
    }
}

/// Réduit un bloc 5.1 en stéréo, sur place, dans les deux premiers canaux :
/// le centre et les arrières s'y ajoutent à -3 dB. Les graves (LFE) sont
/// laissés de côté, comme le veut l'usage : des enceintes ordinaires ne les
/// rendraient pas. Un son stéréo reste tel quel.
pub(crate) fn downmix(frame: &mut [[f32; MAX_BLOCK]; CHANNELS], len: usize) {
    let [left, right, center, _, back_left, back_right] = frame;
    for i in 0..len {
        left[i] += FRAC_1_SQRT_2 * (center[i] + back_left[i]);
        right[i] += FRAC_1_SQRT_2 * (center[i] + back_right[i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; CHANNELS], b: [f32; CHANNELS]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn each_speaker_plays_alone_at_its_own_angle() {
        for (angle, channel) in [
            (0.0, CENTER),
            (30.0, RIGHT),
            (-30.0, LEFT),
            (110.0, BACK_RIGHT),
            (-110.0, BACK_LEFT),
        ] {
            let mut alone = [0.0; CHANNELS];
            alone[channel] = 1.0;
            assert!(close(gains(angle, 0.0), alone), "{angle}°");
            // Un tour de plus revient au même endroit.
            assert!(close(gains(angle + 360.0, 0.0), alone), "{angle}° + 360°");
        }
        // Juste derrière : les deux arrières à égalité.
        let behind = gains(180.0, 0.0);
        assert!((behind[BACK_LEFT] - FRAC_1_SQRT_2).abs() < 1e-3);
        assert!(close(behind, gains(-180.0, 0.0)));
    }

    #[test]
    fn the_power_is_the_same_all_around_and_moves_without_jumps() {
        for spread in [0.0, 0.3, 1.0] {
            let mut previous = gains(-360.0, spread);
            for step in -3_600..=3_600 {
                let now = gains(step as f32 * 0.1, spread);
                let power: f32 = now.iter().map(|g| g * g).sum();
                assert!((power - 1.0).abs() < 1e-3, "{step} : {power}");
                assert_eq!(now[LFE], 0.0);
                for (a, b) in now.iter().zip(previous) {
                    assert!((a - b).abs() < 0.05, "saut à {step} dixièmes de degré");
                }
                previous = now;
            }
        }
        // Étendu au maximum, le son est partout à égalité.
        let everywhere = gains(77.0, 1.0);
        assert!((everywhere[LEFT] - everywhere[BACK_RIGHT]).abs() < 1e-6);
    }

    #[test]
    fn a_stereo_sound_is_left_untouched_by_the_downmix() {
        let mut frame = [[0.0; MAX_BLOCK]; CHANNELS];
        frame[LEFT] = [0.3; MAX_BLOCK];
        frame[RIGHT] = [-0.7; MAX_BLOCK];
        frame[LFE] = [1.0; MAX_BLOCK];
        downmix(&mut frame, MAX_BLOCK);
        assert_eq!(frame[LEFT], [0.3; MAX_BLOCK]);
        assert_eq!(frame[RIGHT], [-0.7; MAX_BLOCK]);

        frame[CENTER] = [0.1; MAX_BLOCK];
        frame[BACK_LEFT] = [0.2; MAX_BLOCK];
        downmix(&mut frame, MAX_BLOCK);
        assert!((frame[LEFT][0] - (0.3 + 0.3 * FRAC_1_SQRT_2)).abs() < 1e-6);
        assert!((frame[RIGHT][0] - (-0.7 + 0.1 * FRAC_1_SQRT_2)).abs() < 1e-6);
    }
}
