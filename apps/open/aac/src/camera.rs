//! The rear camera, on a thread of its own: what it sees, drawn upright and square, for a tile's
//! photo; and the text of any code in view, for a shared board.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;

use violet::camera::{grey, Camera, Develop};
use violet::{Canvas, Rect};

use crate::symbols::SIDE;

/// The side of the picture shown while the camera is open, device pixels.
pub const VIEW: usize = 640;

pub enum Seen {
    /// `VIEW` x `VIEW` pixels, upright.
    Picture(Vec<u32>),
    Code(String),
    Failed,
}

pub struct Eye {
    stop: Arc<AtomicBool>,
    pub seen: Receiver<Seen>,
}

impl Eye {
    /// Open the camera. `codes`: look for a board's code in each frame too.
    pub fn open(codes: bool) -> Eye {
        let stop = Arc::new(AtomicBool::new(false));
        // (one picture waits at most: a slow screen skips frames, it does not fall behind)
        let (tell, seen) = sync_channel(1);
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let mut camera = match Camera::open() {
                Ok(camera) => camera,
                Err(e) => {
                    println!("aac: no camera: {e}");
                    let _ = tell.send(Seen::Failed);
                    return;
                }
            };
            let mut develop = Develop::default();
            let mut view = Canvas::new(VIEW, VIEW);
            while !stopped.load(Ordering::Acquire) {
                let frame = match camera.next() {
                    Ok(frame) => frame,
                    Err(e) => {
                        println!("aac: camera: {e}");
                        let _ = tell.send(Seen::Failed);
                        return;
                    }
                };
                if codes {
                    let (w, h, light) = grey(&frame);
                    if let Some(code) = read(w, h, light) {
                        let _ = tell.send(Seen::Code(code));
                        return;
                    }
                }
                develop.balance(&frame);
                let short = (frame.info.width.min(frame.info.height) / 2).max(1) as usize;
                develop.draw(&frame, &mut view, Rect::new(0, 0, VIEW as i32, VIEW as i32), VIEW.div_ceil(short) as i32);
                if tell.send(Seen::Picture(view.px.to_vec())).is_err() {
                    return;
                }
            }
        });
        Eye { stop, seen }
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The text of a shared board's code in a grey picture, its contrast spread first.
fn read(w: usize, h: usize, mut light: Vec<u8>) -> Option<String> {
    let mut sorted: Vec<u8> = light.iter().step_by(7).copied().collect();
    sorted.sort_unstable();
    let (low, high) = (*sorted.get(sorted.len() / 50)? as i32, sorted[sorted.len() * 49 / 50] as i32);
    if high > low + 8 {
        for v in &mut light {
            *v = ((*v as i32 - low) * 255 / (high - low)).clamp(0, 255) as u8;
        }
    }
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| light[y * w + x]);
    image.detect_grids().into_iter().filter_map(|grid| grid.decode().ok()).map(|(_, text)| text).find(|text| crate::share::is_board(text))
}

/// A picture of the camera as a tile keeps it: RGBA, `SIDE` square.
pub fn photo(view: &[u32]) -> Vec<u8> {
    let step = VIEW / SIDE;
    let mut out = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let mut sum = [0u32; 3];
            for py in 0..step {
                for px in 0..step {
                    let p = view[(y * step + py) * VIEW + x * step + px];
                    sum[0] += p >> 16 & 255;
                    sum[1] += p >> 8 & 255;
                    sum[2] += p & 255;
                }
            }
            out.extend(sum.map(|s| (s / (step * step) as u32) as u8));
            out.push(255);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Board;

    #[test]
    fn a_board_shown_on_a_dim_screen_is_read() {
        let text = crate::share::encode(&Board::starting(0));
        let code = qrcodegen::QrCode::encode_text(&text, qrcodegen::QrCodeEcc::Medium).unwrap();
        let (w, h, m) = (640usize, 480usize, 4i32);
        let (x0, y0) = ((w as i32 - code.size() * m) / 2, (h as i32 - code.size() * m) / 2);
        assert!(y0 > 16, "the code is larger than the picture: {}", code.size());
        let mut light = vec![60u8; w * h];
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (cx, cy) = ((x - x0).div_euclid(m), (y - y0).div_euclid(m));
                let quiet = (-4..code.size() + 4).contains(&cx) && (-4..code.size() + 4).contains(&cy);
                if quiet {
                    light[y as usize * w + x as usize] = if code.get_module(cx, cy) { 40 } else { 90 + (x / 40) as u8 };
                }
            }
        }
        assert_eq!(read(w, h, light), Some(text));
        assert_eq!(read(w, h, vec![9; w * h]), None);
    }

    #[test]
    fn a_photo_is_the_picture_made_small() {
        let mut view = vec![0xFF20_4060u32; VIEW * VIEW];
        view[..VIEW * VIEW / 2].fill(0xFFFF_FFFF);
        let small = photo(&view);
        assert_eq!(small.len(), SIDE * SIDE * 4);
        assert_eq!((&small[..4], &small[small.len() - 4..]), (&[255u8; 4][..], &[0x20u8, 0x40, 0x60, 255][..]));
    }
}
