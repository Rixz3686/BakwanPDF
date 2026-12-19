use std::collections::HashMap;
use std::path::PathBuf;

use bakwan_core::pdf::RenderPriority;
use bakwan_core::vision::{load_image_oriented, make_proxy, warp_and_orient_image};
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, UriSchemeResponder};

use crate::state::{
    BackendState, MAX_ACTIVE_WARPED_PAGES, encode_dynamic_jpeg, encode_rgba_png,
    evict_inactive_warped,
};

fn parse_query(query: Option<&str>) -> HashMap<&str, &str> {
    let mut map = HashMap::new();
    let Some(q) = query else {
        return map;
    };
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k, v);
        }
    }
    map
}

fn error_response(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "http://tauri.localhost")
        .body(msg.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn binary_rgba_response(width: u32, height: u32, data: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "http://tauri.localhost")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "X-Image-Width, X-Image-Height",
        )
        .header("X-Image-Width", width.to_string())
        .header("X-Image-Height", height.to_string())
        .body(data)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn png_response(bytes: Vec<u8>, cache_max_age: u32) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, format!("public, max-age={cache_max_age}"))
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "http://tauri.localhost")
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn image_response(bytes: Vec<u8>, cache_max_age: u32) -> Response<Vec<u8>> {
    let content_type = if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else {
        "image/png"
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, format!("public, max-age={cache_max_age}"))
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "http://tauri.localhost")
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn is_valid_thumb_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 80
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn allowed_origin(origin: Option<&str>) -> &'static str {
    match origin {
        Some("http://localhost:5173") => "http://localhost:5173",
        Some("http://127.0.0.1:5173") => "http://127.0.0.1:5173",
        Some("http://localhost:1420") => "http://localhost:1420",
        Some("http://127.0.0.1:1420") => "http://127.0.0.1:1420",
        Some("tauri://localhost") => "tauri://localhost",
        Some("https://tauri.localhost") => "https://tauri.localhost",
        _ => "http://tauri.localhost",
    }
}

fn with_cors(mut resp: Response<Vec<u8>>, origin: &'static str) -> Response<Vec<u8>> {
    if let Ok(val) = origin.parse() {
        resp.headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
    }
    resp
}

pub fn handle_bakwan_protocol(
    app: &AppHandle,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let origin = allowed_origin(
        request
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok()),
    );
    let uri = request.uri().clone();
    let path_str = uri.path().trim_start_matches('/').to_string();
    let query_str = uri.query().map(ToOwned::to_owned);
    let app_handle = app.clone();

    tauri::async_runtime::spawn(Box::pin(async move {
        let resp = dispatch_protocol(&app_handle, &path_str, query_str.as_deref()).await;
        responder.respond(with_cors(resp, origin));
    }));
}

#[inline(never)]
async fn handle_scanner_preview_warped_rgba(
    backend: &BackendState,
    page_id: u64,
) -> Response<Vec<u8>> {
    let cached = match backend.scanner_images.lock() {
        Ok(mut buffers) => {
            let Some(entry) = buffers.get_mut(&page_id) else {
                return error_response(StatusCode::NOT_FOUND, "Scanner buffer not found");
            };
            if let Some((w, h, ref raw)) = entry.warped_proxy_rgba {
                entry.last_used_seq = backend.next_scanner_seq();
                Some((w, h, raw.clone()))
            } else {
                None
            }
        }
        Err(_) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Buffer lock failed");
        }
    };
    if let Some((w, h, raw)) = cached {
        return binary_rgba_response(w, h, raw);
    }

    let page_snapshot = backend
        .app
        .lock()
        .ok()
        .and_then(|a| a.scanner.pages.iter().find(|p| p.id == page_id).cloned());
    let Some(page) = page_snapshot.filter(|p| p.scanned) else {
        return error_response(StatusCode::NOT_FOUND, "Warped RGBA proxy not ready");
    };

    let regen = tauri::async_runtime::spawn_blocking(move || {
        let raw = load_image_oriented(&page.path).ok()?;
        let warped = warp_and_orient_image(&raw, &page);
        drop(raw);
        let warped_proxy = make_proxy(&warped, 1400);
        let warped_rgba = warped_proxy.to_rgba8();
        let w = warped_rgba.width();
        let h = warped_rgba.height();
        let raw_rgba = warped_rgba.into_raw();
        let warped_jpeg = encode_dynamic_jpeg(&warped_proxy, 88).ok()?;
        Some((warped, w, h, raw_rgba, warped_jpeg))
    })
    .await
    .ok()
    .flatten();

    let Some((warped, w, h, raw_rgba, warped_jpeg)) = regen else {
        return error_response(StatusCode::NOT_FOUND, "Warped RGBA regen failed");
    };

    if let Ok(mut buffers) = backend.scanner_images.lock()
        && let Some(entry) = buffers.get_mut(&page_id)
    {
        entry.warped_full = Some(warped);
        entry.warped_proxy_rgba = Some((w, h, raw_rgba.clone()));
        entry.warped_proxy_bytes = Some(warped_jpeg);
        entry.last_used_seq = backend.next_scanner_seq();
        evict_inactive_warped(&mut buffers, MAX_ACTIVE_WARPED_PAGES);
    }

    binary_rgba_response(w, h, raw_rgba)
}

async fn dispatch_protocol(
    app: &AppHandle,
    path: &str,
    query: Option<&str>,
) -> Response<Vec<u8>> {
    let Some(backend) = app.try_state::<BackendState>() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Backend state unavailable");
    };
    let q = parse_query(query);
    let fmt = q.get("fmt").copied().unwrap_or("png");
    let priority = match q.get("priority").copied() {
        Some("high") => RenderPriority::High,
        Some("low") => RenderPriority::Low,
        _ => RenderPriority::Normal,
    };

    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match segs.as_slice() {
        ["pdf-page", source_s, page_s, dim_s] => {
            let Ok(source_id) = source_s.parse::<u64>() else {
                return error_response(StatusCode::BAD_REQUEST, "Invalid source_id");
            };
            let Ok(page_index) = page_s.parse::<usize>() else {
                return error_response(StatusCode::BAD_REQUEST, "Invalid page_index");
            };
            let Ok(raw_dim) = dim_s.parse::<u32>() else {
                return error_response(StatusCode::BAD_REQUEST, "Invalid max_dim");
            };
            let clamped_dim = raw_dim.clamp(64, 2400);

            let src_path: Option<PathBuf> = backend
                .app
                .lock()
                .ok()
                .and_then(|a| {
                    a.toolkit
                        .sources
                        .iter()
                        .find(|s| s.id == source_id)
                        .map(|s| s.path.clone())
                });
            let Some(pdf_path) = src_path else {
                return error_response(StatusCode::NOT_FOUND, "PDF source not found");
            };

            if fmt != "rgba" {
                let cache_key = (source_id, page_index, clamped_dim);
                if let Ok(mut cache) = backend.pdf_png_cache.lock()
                    && let Some(cached) = cache.get(&cache_key)
                {
                    return png_response(cached.clone(), 3600);
                }
            }

            let pdfium = backend.pdfium.clone();
            let cancel = if priority == RenderPriority::Low {
                Some(backend.current_render_token("viewer-prefetch"))
            } else {
                None
            };
            let want_rgba = fmt == "rgba";
            let rendered = tauri::async_runtime::spawn_blocking(move || {
                let img = pdfium.render_page_with_priority(
                    source_id,
                    pdf_path,
                    page_index,
                    clamped_dim,
                    priority,
                    cancel,
                )?;
                if want_rgba {
                    let w = img.width();
                    let h = img.height();
                    Some(Err((w, h, img.into_raw())))
                } else {
                    encode_rgba_png(&img).ok().map(Ok)
                }
            })
            .await
            .ok()
            .flatten();

            match rendered {
                Some(Err((w, h, raw))) => binary_rgba_response(w, h, raw),
                Some(Ok(png)) => {
                    if let Ok(mut cache) = backend.pdf_png_cache.lock() {
                        let size = png.len();
                        cache.put((source_id, page_index, clamped_dim), png.clone(), size);
                    }
                    png_response(png, 3600)
                }
                None => error_response(StatusCode::NOT_FOUND, "Render aborted or failed"),
            }
        }
        ["pdf-tile", source_s, page_s, fw_s, fh_s, x_s, y_s, w_s, h_s] => {
            let (
                Ok(source_id),
                Ok(page_index),
                Ok(full_w),
                Ok(full_h),
                Ok(tile_x),
                Ok(tile_y),
                Ok(tile_w),
                Ok(tile_h),
            ) = (
                source_s.parse::<u64>(),
                page_s.parse::<usize>(),
                fw_s.parse::<u32>(),
                fh_s.parse::<u32>(),
                x_s.parse::<u32>(),
                y_s.parse::<u32>(),
                w_s.parse::<u32>(),
                h_s.parse::<u32>(),
            ) else {
                return error_response(StatusCode::BAD_REQUEST, "Invalid tile parameters");
            };

            let src_path: Option<PathBuf> = backend
                .app
                .lock()
                .ok()
                .and_then(|a| {
                    a.toolkit
                        .sources
                        .iter()
                        .find(|s| s.id == source_id)
                        .map(|s| s.path.clone())
                });
            let Some(pdf_path) = src_path else {
                return error_response(StatusCode::NOT_FOUND, "PDF source not found");
            };

            let pdfium = backend.pdfium.clone();
            let cancel = backend.current_render_token("viewer-tile");
            let want_rgba = fmt == "rgba";
            let rendered = tauri::async_runtime::spawn_blocking(move || {
                let img = pdfium.render_tile(
                    source_id,
                    pdf_path,
                    page_index,
                    full_w.clamp(16, 8192),
                    full_h.clamp(16, 12000),
                    tile_x,
                    tile_y,
                    tile_w.clamp(1, 2048),
                    tile_h.clamp(1, 2048),
                    RenderPriority::High,
                    Some(cancel),
                )?;
                if want_rgba {
                    let w = img.width();
                    let h = img.height();
                    Some(Err((w, h, img.into_raw())))
                } else {
                    encode_rgba_png(&img).ok().map(Ok)
                }
            })
            .await
            .ok()
            .flatten();

            match rendered {
                Some(Err((w, h, raw))) => binary_rgba_response(w, h, raw),
                Some(Ok(png)) => png_response(png, 300),
                None => error_response(StatusCode::NOT_FOUND, "Tile render aborted or failed"),
            }
        }
        ["scanner-preview", page_s, kind, _rev] => {
            let Ok(page_id) = page_s.parse::<u64>() else {
                return error_response(StatusCode::BAD_REQUEST, "Invalid page_id");
            };

            if *kind == "warped" && fmt == "rgba" {
                return Box::pin(handle_scanner_preview_warped_rgba(&backend, page_id)).await;
            }

            let bytes = {
                let Ok(buffers) = backend.scanner_images.lock() else {
                    return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Buffer lock failed");
                };
                let Some(entry) = buffers.get(&page_id) else {
                    return error_response(StatusCode::NOT_FOUND, "Scanner buffer not found");
                };
                match *kind {
                    "preview" => entry
                        .preview_bytes
                        .as_ref()
                        .unwrap_or(&entry.raw_proxy_bytes)
                        .clone(),
                    "warped" => entry
                        .warped_proxy_bytes
                        .as_ref()
                        .unwrap_or(&entry.raw_proxy_bytes)
                        .clone(),
                    _ => entry.raw_proxy_bytes.clone(),
                }
            };
            image_response(bytes, 60)
        }
        ["recent-thumb", key] => {
            if !is_valid_thumb_key(key) {
                return error_response(StatusCode::BAD_REQUEST, "Invalid thumb key");
            }
            let thumb_path = backend
                .cache_dir
                .lock()
                .ok()
                .and_then(|d| d.as_ref().map(|p| p.join("thumbs").join(format!("{key}.png"))));
            let Some(path) = thumb_path else {
                return error_response(StatusCode::NOT_FOUND, "Cache dir unavailable");
            };
            match tokio::fs::read(&path).await {
                Ok(bytes) => png_response(bytes, 86400),
                Err(_) => error_response(StatusCode::NOT_FOUND, "Thumbnail not found"),
            }
        }
        _ => error_response(StatusCode::NOT_FOUND, "Unknown bakwan protocol route"),
    }
}
