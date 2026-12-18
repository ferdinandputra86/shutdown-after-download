//! Ikon AutoOff, digambar lewat kode: tombol power yang batang-nya berupa panah unduh.
//! Dipakai untuk ikon jendela, tray, dan file .ico (lihat examples/genicon.rs).

type V = (f32, f32);

fn len(a: V, b: V) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Jarak ke segmen a-b dikurangi radius (kapsul dengan ujung bulat).
fn capsule(p: V, a: V, b: V, r: f32) -> f32 {
    let (pa, ba) = ((p.0 - a.0, p.1 - a.1), (b.0 - a.0, b.1 - a.1));
    let h = ((pa.0 * ba.0 + pa.1 * ba.1) / (ba.0 * ba.0 + ba.1 * ba.1)).clamp(0.0, 1.0);
    len(p, (a.0 + ba.0 * h, a.1 + ba.1 * h)) - r
}

/// Cincin power: busur dengan celah di atas dan ujung bulat.
fn ring(p: V) -> f32 {
    const C: V = (0.5, 0.5);
    const R: f32 = 0.265;
    const T: f32 = 0.05;
    const G: f32 = 0.62; // setengah sudut celah (radian)
    let (dx, dy) = (p.0 - C.0, p.1 - C.1);
    let mut phi = dx.atan2(-dy); // 0 = atas, searah jarum jam
    if phi < 0.0 {
        phi += std::f32::consts::TAU;
    }
    if phi >= G && phi <= std::f32::consts::TAU - G {
        (len(p, C) - R).abs() - T
    } else {
        let e1 = (C.0 + R * G.sin(), C.1 - R * G.cos());
        let e2 = (C.0 - R * G.sin(), C.1 - R * G.cos());
        len(p, e1).min(len(p, e2)) - T
    }
}

/// Panah unduh: batang menembus celah cincin seperti batang tombol power.
fn arrow(p: V) -> f32 {
    const R: f32 = 0.044;
    let shaft = capsule(p, (0.5, 0.205), (0.5, 0.595), R);
    let l = capsule(p, (0.5 - 0.108, 0.488), (0.5, 0.596), R);
    let r = capsule(p, (0.5 + 0.108, 0.488), (0.5, 0.596), R);
    shaft.min(l).min(r)
}

fn glyph(p: V) -> f32 {
    ring(p).min(arrow(p))
}

fn squircle(p: V) -> f32 {
    let half = 0.5 - 0.012;
    let r = 0.23;
    let (qx, qy) = ((p.0 - 0.5).abs() - (half - r), (p.1 - 0.5).abs() - (half - r));
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Satu titik contoh, hasilnya RGBA premultiplied.
fn sample(p: V) -> [f32; 4] {
    if squircle(p) > 0.0 {
        return [0.0; 4];
    }
    // gradien diagonal ungu -> cyan
    let t = ((p.0 + p.1) / 2.0).clamp(0.0, 1.0);
    let mut c = [mix(0.43, 0.10, t), mix(0.36, 0.78, t), mix(1.0, 0.95, t)];
    // kilau lembut di bagian atas
    let hl = (0.20 * (1.0 - p.1 / 0.55)).max(0.0);
    for ch in &mut c {
        *ch = mix(*ch, 1.0, hl);
    }
    // bayangan glyph (digeser sedikit ke bawah)
    let ds = glyph((p.0, p.1 - 0.02));
    let sh = (0.30 * (0.5 - ds / 0.05).clamp(0.0, 1.0)).clamp(0.0, 0.3);
    for ch in &mut c {
        *ch *= 1.0 - sh;
    }
    // glyph putih
    if glyph(p) < 0.0 {
        c = [1.0, 1.0, 1.0];
    }
    [c[0], c[1], c[2], 1.0]
}

/// RGBA (tidak premultiplied) berukuran size x size, dengan supersampling.
pub fn make_icon(size: u32) -> Vec<u8> {
    let ss = 4u32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let u = (x as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32;
                    let s = sample((u, v));
                    for k in 0..4 {
                        acc[k] += s[k];
                    }
                }
            }
            let n = (ss * ss) as f32;
            let a = acc[3] / n;
            let i = ((y * size + x) * 4) as usize;
            if a > 0.0 {
                for k in 0..3 {
                    out[i + k] = ((acc[k] / n / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            out[i + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

/// File .ico berisi beberapa ukuran (entri BMP 32-bit).
#[allow(dead_code)]
pub fn make_ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<Vec<u8>> = Vec::new();
    for &s in sizes {
        let rgba = make_icon(s);
        let mut d = Vec::new();
        d.extend_from_slice(&40u32.to_le_bytes());
        d.extend_from_slice(&(s as i32).to_le_bytes());
        d.extend_from_slice(&((s * 2) as i32).to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&32u16.to_le_bytes());
        d.extend_from_slice(&[0u8; 24]); // kompresi, ukuran, dpi, palet = 0
        for y in (0..s).rev() {
            for x in 0..s {
                let i = ((y * s + x) * 4) as usize;
                d.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        let mask_row = (s.div_ceil(32) * 4) as usize;
        d.extend(std::iter::repeat(0u8).take(mask_row * s as usize));
        images.push(d);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (i, &s) in sizes.iter().enumerate() {
        let b = if s >= 256 { 0 } else { s as u8 };
        out.extend_from_slice(&[b, b, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(images[i].len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += images[i].len() as u32;
    }
    for im in images {
        out.extend_from_slice(&im);
    }
    out
}
