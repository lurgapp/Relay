use qrcode::{Color, QrCode};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Renders a QR payload string into a crisp RGBA Slint image with a 4-module quiet zone.
pub fn generate_qr_image(payload: &str, scale: usize) -> Result<Image, String> {
    let code = QrCode::new(payload.as_bytes()).map_err(|e| format!("QR encode error: {e}"))?;
    let modules = code.width();
    let quiet = 3usize;
    let total_modules = modules + quiet * 2;
    let px_size = total_modules * scale;

    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(px_size as u32, px_size as u32);
    let pixels = buffer.make_mut_slice();
    pixels.fill(Rgba8Pixel {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    });

    let dark = Rgba8Pixel {
        r: 15,
        g: 15,
        b: 15,
        a: 255,
    };

    for my in 0..modules {
        for mx in 0..modules {
            if code[(mx, my)] == Color::Dark {
                let start_x = (mx + quiet) * scale;
                let start_y = (my + quiet) * scale;
                for dy in 0..scale {
                    let row = (start_y + dy) * px_size;
                    for dx in 0..scale {
                        pixels[row + start_x + dx] = dark;
                    }
                }
            }
        }
    }

    Ok(Image::from_rgba8(buffer))
}
