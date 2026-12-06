const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn res_entry(out: &mut Vec<u8>, typ: u16, name: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&typ.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0x0409u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn ico_to_res(ico: &[u8], group: u16) -> Vec<u8> {
    let u16_at = |o: usize| u16::from_le_bytes([ico[o], ico[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([ico[o], ico[o + 1], ico[o + 2], ico[o + 3]]);
    assert!(ico.len() > 6 && u16_at(2) == 1, "assets/abra.ico bukan berkas ikon");
    let count = u16_at(4) as usize;
    let mut res = Vec::new();
    res_entry(&mut res, 0, 0, 0, &[]);
    let mut dir = Vec::new();
    dir.extend_from_slice(&0u16.to_le_bytes());
    dir.extend_from_slice(&1u16.to_le_bytes());
    dir.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let e = 6 + 16 * i;
        let (size, offset) = (u32_at(e + 8) as usize, u32_at(e + 12) as usize);
        let id = (i + 1) as u16;
        res_entry(&mut res, RT_ICON, id, 0x1010, &ico[offset..offset + size]);
        let planes = u16_at(e + 4).max(1);
        let bits = if u16_at(e + 6) == 0 { 32 } else { u16_at(e + 6) };
        dir.extend_from_slice(&ico[e..e + 4]);
        dir.extend_from_slice(&planes.to_le_bytes());
        dir.extend_from_slice(&bits.to_le_bytes());
        dir.extend_from_slice(&(size as u32).to_le_bytes());
        dir.extend_from_slice(&id.to_le_bytes());
    }
    res_entry(&mut res, RT_GROUP_ICON, group, 0x1030, &dir);
    res
}

fn squircle_sd(px: f32, py: f32, half: f32, r: f32) -> f32 {
    let qx = px.abs() - (half - r);
    let qy = py.abs() - (half - r);
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}

fn render_winos_icon_bgra(n: u32) -> Vec<u8> {
    let nf = n as f32;
    let ss = if n <= 48 { 4u32 } else { 2u32 };
    let half = 0.45f32;
    let rad = 0.13f32;
    let pad = 0.25f32;
    let gap = 0.055f32;
    let pane = (1.0 - 2.0 * pad - gap) / 2.0;
    let pr = 0.032f32;
    let panes = [
        (pad + pane / 2.0, pad + pane / 2.0),
        (pad + pane + gap + pane / 2.0, pad + pane / 2.0),
        (pad + pane / 2.0, pad + pane + gap + pane / 2.0),
        (pad + pane + gap + pane / 2.0, pad + pane + gap + pane / 2.0),
    ];
    let mut bgra = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (mut a_bg, mut a_rim, mut a_inner, mut a_pane, mut a_pane_rim) = (0f32, 0f32, 0f32, 0f32, 0f32);
            for sy in 0..ss {
                for sx in 0..ss {
                    let u = (x as f32 + (sx as f32 + 0.5) / ss as f32) / nf;
                    let v = (y as f32 + (sy as f32 + 0.5) / ss as f32) / nf;
                    let d = squircle_sd(u - 0.5, v - 0.5, half, rad);
                    if d <= 0.0 {
                        a_bg += 1.0;
                        if d >= -0.026 {
                            a_rim += 1.0;
                        } else if d >= -0.052 {
                            a_inner += 1.0;
                        }
                    }
                    let pd = panes
                        .iter()
                        .map(|&(cx, cy)| squircle_sd(u - cx, v - cy, pane / 2.0, pr))
                        .fold(f32::MAX, f32::min);
                    if pd <= 0.0 {
                        a_pane += 1.0;
                        if pd >= -0.014 {
                            a_pane_rim += 1.0;
                        }
                    }
                }
            }
            let samples = (ss * ss) as f32;
            let cov_bg = a_bg / samples;
            let cov_rim = a_rim / samples;
            let cov_inner = a_inner / samples;
            let cov_pane = a_pane / samples;
            let cov_pane_rim = a_pane_rim / samples;

            let u = (x as f32 + 0.5) / nf;
            let v = (y as f32 + 0.5) / nf;
            // Liquid Glass iridescent backdrop (sapphire -> cyan -> soft violet caustic)
            let diag = ((u + v) * 0.5).clamp(0.0, 1.0);
            let glow_c = ((-((u - 0.38).powi(2) + (v - 0.32).powi(2)) * 7.5).exp()).clamp(0.0, 1.0);
            let glow_b = ((-((u - 0.68).powi(2) + (v - 0.72).powi(2)) * 6.5).exp()).clamp(0.0, 1.0);

            let mut r = 24.0 * (1.0 - diag) + 32.0 * diag + glow_c * 38.0 + glow_b * 78.0;
            let mut g = 62.0 * (1.0 - diag) + 42.0 * diag + glow_c * 135.0 + glow_b * 52.0;
            let mut b = 128.0 * (1.0 - diag) + 110.0 * diag + glow_c * 145.0 + glow_b * 135.0;

            // Curved liquid specular sheen on upper dome
            let dome = ((0.44 - v) / 0.36).clamp(0.0, 1.0);
            let sheen = dome * dome * (0.28 + 0.22 * (1.0 - (u - 0.35).abs() * 2.0).max(0.0));
            r += sheen * 165.0;
            g += sheen * 205.0;
            b += sheen * 245.0;

            // Inner bevel shadow
            r *= 1.0 - cov_inner * 0.18;
            g *= 1.0 - cov_inner * 0.16;
            b *= 1.0 - cov_inner * 0.12;

            // Refractive Liquid Glass outer rim (bright top-left & bottom-right)
            let rim_ang = (1.0 - (u + v) * 0.5).powf(1.4) * 0.95 + ((u + v) * 0.5).powf(2.2) * 0.55;
            let rim_k = (cov_rim * rim_ang).clamp(0.0, 1.0);
            r = r * (1.0 - rim_k * 0.75) + 235.0 * (rim_k * 0.75);
            g = g * (1.0 - rim_k * 0.75) + 246.0 * (rim_k * 0.75);
            b = b * (1.0 - rim_k * 0.75) + 255.0 * (rim_k * 0.75);

            // Frosted-crystal 4-pane emblem with bright glass edge
            let pane_fill = cov_pane * 0.78;
            let pane_r = 215.0 + (1.0 - v) * 35.0;
            let pane_g = 238.0 + (1.0 - v) * 17.0;
            let pane_b = 255.0;
            r = r * (1.0 - pane_fill) + pane_r * pane_fill + cov_pane_rim * 32.0;
            g = g * (1.0 - pane_fill) + pane_g * pane_fill + cov_pane_rim * 32.0;
            b = b * (1.0 - pane_fill) + pane_b * pane_fill + cov_pane_rim * 32.0;

            // Bottom-up row order for BMP-in-ICO
            let dst_y = n - 1 - y;
            let idx = ((dst_y * n + x) * 4) as usize;
            bgra[idx] = b.round().clamp(0.0, 255.0) as u8;
            bgra[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            bgra[idx + 2] = r.round().clamp(0.0, 255.0) as u8;
            bgra[idx + 3] = (cov_bg * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    bgra
}

fn build_winos_ico() -> Vec<u8> {
    let sizes = [16u32, 32, 48, 256];
    let mut images: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &n in &sizes {
        let bgra = render_winos_icon_bgra(n);
        let and_stride = ((n + 31) / 32) * 4;
        let and_len = (and_stride * n) as usize;
        let mut img = Vec::with_capacity(40 + bgra.len() + and_len);
        img.extend_from_slice(&40u32.to_le_bytes());
        img.extend_from_slice(&(n as i32).to_le_bytes());
        img.extend_from_slice(&((n * 2) as i32).to_le_bytes());
        img.extend_from_slice(&1u16.to_le_bytes());
        img.extend_from_slice(&32u16.to_le_bytes());
        img.extend_from_slice(&0u32.to_le_bytes());
        img.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
        img.extend_from_slice(&[0u8; 16]);
        img.extend_from_slice(&bgra);
        let mut and_mask = vec![0u8; and_len];
        for row in 0..n {
            for col in 0..n {
                let a = bgra[((row * n + col) * 4 + 3) as usize];
                if a == 0 {
                    and_mask[(row * and_stride + col / 8) as usize] |= 1 << (7 - (col % 8));
                }
            }
        }
        img.extend_from_slice(&and_mask);
        images.push((n, img));
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (n, img) in &images {
        let dim = if *n >= 256 { 0u8 } else { *n as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += img.len();
    }
    for (_, img) in images {
        ico.extend_from_slice(&img);
    }
    ico
}

fn embed_icon() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR unset");
    let assets = std::path::Path::new(&manifest_dir).join("../../assets");
    let winos = assets.join("winos.ico");
    let data = build_winos_ico();
    let _ = std::fs::write(&winos, &data);
    println!("cargo:rerun-if-changed={}", winos.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("winos_icon.res");
    std::fs::write(&out, ico_to_res(&data, 1)).expect("gagal menulis winos_icon.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
