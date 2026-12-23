//! 手机扫码邀请：一次性/限时邀请 token 换 Cookie，并生成二维码 PNG（qrcodegen + 内置 PNG 编码）。

use base64::Engine as _;
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::{json, Value};
use sqlx::Row;

use crate::state::{now_ms, AppState};

pub fn qr_png(text: &str, scale: i32) -> Result<Vec<u8>, String> {
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).map_err(|e| format!("{e:?}"))?;
    let n = qr.size();
    let scale = scale.clamp(2, 12);
    let border = 4 * scale;
    let size = n * scale + border * 2;
    let mut pixels = vec![255u8; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let mx = (x - border) / scale;
            let my = (y - border) / scale;
            if mx >= 0 && my >= 0 && mx < n && my < n && qr.get_module(mx, my) {
                pixels[(y * size + x) as usize] = 0;
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, size as u32, size as u32);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&pixels).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

pub async fn create_invite(
    st: &AppState,
    base: &str,
    ttl_hours: i64,
    max_uses: i64,
) -> Result<Value, String> {
    let ttl = ttl_hours.clamp(1, 24 * 30);
    let token = crate::resolver::random_token(20);
    let now = now_ms();
    let expires_at = now + ttl * 3600 * 1000;
    let max_uses = max_uses.clamp(0, 100000);
    sqlx::query(
        "INSERT INTO invites (token, created_at, expires_at, max_uses, uses) VALUES (?, ?, ?, ?, 0)",
    )
    .bind(&token)
    .bind(now)
    .bind(expires_at)
    .bind(max_uses)
    .execute(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    let _ = sqlx::query("DELETE FROM invites WHERE expires_at < ?")
        .bind(now - 7 * 24 * 3600 * 1000)
        .execute(&st.db)
        .await;
    let base = base.trim_end_matches('/');
    let url = format!("{}/?invite={}", base, token);
    let png = qr_png(&url, 6)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    Ok(json!({
        "token": token,
        "url": url,
        "expires_at": expires_at,
        "max_uses": max_uses,
        "qr_png_base64": b64,
        "qr_data_url": format!("data:image/png;base64,{}", b64),
        "auth_required": st.cfg.access_token.is_some(),
    }))
}

/// 校验并消耗一次邀请；返回 Some(access_token) 表示需要下发 km_access Cookie。
pub async fn redeem_invite(st: &AppState, token: &str) -> Result<Option<String>, String> {
    let token = token.trim();
    if token.is_empty() || token.len() > 64 {
        return Err("邀请无效".into());
    }
    let row = sqlx::query(
        "SELECT expires_at, max_uses, uses, revoked FROM invites WHERE token = ?",
    )
    .bind(token)
    .fetch_optional(&st.db)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "邀请不存在或已失效".to_string())?;
    let expires_at: i64 = row.try_get("expires_at").unwrap_or(0);
    let max_uses: i64 = row.try_get("max_uses").unwrap_or(0);
    let uses: i64 = row.try_get("uses").unwrap_or(0);
    let revoked: i64 = row.try_get("revoked").unwrap_or(0);
    if revoked != 0 || expires_at <= now_ms() {
        return Err("邀请已过期或已撤销".into());
    }
    if max_uses > 0 && uses >= max_uses {
        return Err("邀请使用次数已达上限".into());
    }
    sqlx::query("UPDATE invites SET uses = uses + 1 WHERE token = ?")
        .bind(token)
        .execute(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(st.cfg.access_token.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_header_and_signature() {
        let p = qr_png("https://music.example.com/?invite=abc123", 4).unwrap();
        assert_eq!(&p[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert!(p.windows(4).any(|w| w == b"IEND"));
        assert!(p.len() > 200);
        assert!(p.len() < 20000, "压缩后 PNG 应小于 20KB，实际 {}", p.len());
    }
}
