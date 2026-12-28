//! Les images des modules « Image » : chaque fichier est lu une fois, puis
//! gardé en texture.

use std::collections::HashMap;

use egui::{ColorImage, Context, TextureFilter, TextureHandle, TextureOptions};
use image::ImageDecoder as _;

/// Plus grand côté gardé d'une image, en pixels : au-delà, elle est réduite.
const MAX_SIDE: usize = 4096;

/// Images déjà lues, par chemin de fichier ; un fichier illisible garde sa
/// raison, pour ne pas être relu à chaque image affichée.
#[derive(Default)]
pub(crate) struct Pictures(HashMap<String, Result<TextureHandle, String>>);

impl Pictures {
    /// Texture de l'image du fichier `path`, lue à la première demande.
    pub fn get(&mut self, ctx: &Context, path: &str) -> Result<TextureHandle, String> {
        self.0
            .entry(path.to_owned())
            .or_insert_with(|| load(ctx, path).map_err(|e| e.to_string()))
            .clone()
    }

    /// Oublie ce qui a été lu de `path` : le fichier sera relu.
    pub fn forget(&mut self, path: &str) {
        self.0.remove(path);
    }
}

fn load(ctx: &Context, path: &str) -> image::ImageResult<TextureHandle> {
    let mut decoder = image::ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    // Une photo dit dans quel sens la regarder.
    let orientation = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    let side = ctx.input(|i| i.max_texture_side).min(MAX_SIDE) as u32;
    if picture.width() > side || picture.height() > side {
        picture = picture.thumbnail(side, side);
    }
    let rgba = picture.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let pixels = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    // Les réductions de l'image gardent son dessin quand la vue s'éloigne.
    let options = TextureOptions {
        mipmap_mode: Some(TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    Ok(ctx.load_texture(path, pixels, options))
}
