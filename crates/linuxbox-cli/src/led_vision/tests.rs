//! Unit tests for optical ROI tracking, HTTP snapshot decoding, and LED state synthesis.

use super::*;
use image::{ImageFormat, Rgb, RgbImage};
use linuxbox_schema::{LedGroup, LedPinDrive, PinDriveState};
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

// Bounded test image canvas coordinates (120x80) and normalized RGB float->u8 color falloffs.
#[allow(
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]
fn paint_led(img: &mut RgbImage, cx: i32, cy: i32, halo_rgb: [u8; 3], peak_scale: f32) {
    let (w, h) = img.dimensions();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let d = (((x - cx).pow(2) + (y - cy).pow(2)) as f32).sqrt();
            if d <= 9.0 {
                let p = img.get_pixel_mut(x as u32, y as u32);
                if d <= 2.2 && peak_scale >= 0.9 {
                    *p = Rgb([255, 255, 255]);
                } else {
                    let falloff = ((9.0 - d) / 9.0) * peak_scale;
                    let r = (12.0 + f32::from(halo_rgb[0]) * falloff).min(255.0) as u8;
                    let g = (12.0 + f32::from(halo_rgb[1]) * falloff).min(255.0) as u8;
                    let b = (12.0 + f32::from(halo_rgb[2]) * falloff).min(255.0) as u8;
                    *p = Rgb([r, g, b]);
                }
            }
        }
    }
}

fn base_scene() -> RgbImage {
    let mut img = RgbImage::from_pixel(120, 80, Rgb([12, 12, 14]));
    paint_led(&mut img, 28, 40, [0, 235, 20], 1.0);
    img
}

#[test]
fn vision_isolates_moving_roi_and_classifies_blown_out_led_colors() {
    let spec: &[(&str, [u8; 3], f32, bool)] = &[
        ("green", [0, 235, 20], 1.0, false),
        ("lime", [150, 235, 0], 1.0, false),
        ("orange", [240, 120, 0], 1.0, false),
        ("red_weak", [220, 10, 10], 0.35, false),
        ("red_strong", [240, 10, 10], 1.0, false),
        ("off", [0, 0, 0], 0.0, true),
    ];

    let mut frames = Vec::new();
    for &(_, halo, scale, is_off) in spec {
        let mut img = base_scene();
        if !is_off {
            paint_led(&mut img, 84, 40, halo, scale);
        }
        frames.push(img);
    }

    let refs: Vec<&RgbImage> = frames.iter().collect();
    let dark_ref = compute_dark_reference(&refs).unwrap();
    let (dmap, w, h) = compute_delta_map(&refs).unwrap();
    let roi = detect_hotspot_roi(&dmap, w, h, 24.0).expect("Net LED hotspot");

    assert!((roi.cx - 84.0).abs() < 3.0, "roi.cx={}", roi.cx);
    assert!((roi.cy - 40.0).abs() < 3.0, "roi.cy={}", roi.cy);

    let samples: Vec<RoiSample> = frames.iter().map(|f| measure_roi_color(f, &dark_ref, &roi)).collect();
    let labels = classify_matrix_samples(&samples);
    let expected: Vec<&str> = spec.iter().map(|s| s.0).collect();
    assert_eq!(labels, expected);

    let emerald_samples = vec![
        RoiSample { energy: 70.0, peak_delta: 215.0, hue_deg: 170.5, sat: 0.95, dr_mean: 4.0, dg_mean: 60.0, db_mean: 35.0 },
        RoiSample { energy: 68.0, peak_delta: 210.0, hue_deg: 225.0, sat: 0.96, dr_mean: 2.0, dg_mean: 12.0, db_mean: 66.0 },
    ];
    assert_eq!(classify_matrix_samples(&emerald_samples), vec!["green".to_string(), "blue".to_string()]);
}

#[test]
fn http_fetch_supports_jpeg_chunked_png_and_mjpeg_streams() {
    let mut src_img = RgbImage::from_pixel(16, 16, Rgb([10, 220, 30]));
    src_img.put_pixel(8, 8, Rgb([255, 255, 255]));

    let mut jpg_bytes = Vec::new();
    image::DynamicImage::ImageRgb8(src_img.clone()).write_to(&mut Cursor::new(&mut jpg_bytes), ImageFormat::Jpeg).unwrap();

    let mut png_bytes = Vec::new();
    image::DynamicImage::ImageRgb8(src_img).write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png).unwrap();

    let listener_jpg = TcpListener::bind("127.0.0.1:0").unwrap();
    let port_jpg = listener_jpg.local_addr().unwrap().port();
    let j_clone = jpg_bytes.clone();
    let h1 = thread::spawn(move || {
        let (mut sock, _) = listener_jpg.accept().unwrap();
        let mut req_buf = [0u8; 512];
        let _ = sock.read(&mut req_buf);
        let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", j_clone.len());
        sock.write_all(hdr.as_bytes()).unwrap();
        sock.write_all(&j_clone).unwrap();
    });
    let img1 = fetch_camera_frame(&format!("http://127.0.0.1:{port_jpg}/shot.jpg"), Duration::from_secs(3)).unwrap();
    assert_eq!(img1.dimensions(), (16, 16));
    h1.join().unwrap();

    let listener_png = TcpListener::bind("127.0.0.1:0").unwrap();
    let port_png = listener_png.local_addr().unwrap().port();
    let h2 = thread::spawn(move || {
        let (mut sock, _) = listener_png.accept().unwrap();
        let mut req_buf = [0u8; 512];
        let _ = sock.read(&mut req_buf);
        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        sock.write_all(hdr.as_bytes()).unwrap();
        let mid = png_bytes.len() / 2;
        for chunk in [&png_bytes[..mid], &png_bytes[mid..]] {
            sock.write_all(format!("{:x}\r\n", chunk.len()).as_bytes()).unwrap();
            sock.write_all(chunk).unwrap();
            sock.write_all(b"\r\n").unwrap();
        }
        sock.write_all(b"0\r\n\r\n").unwrap();
    });
    let img2 = fetch_camera_frame(&format!("http://127.0.0.1:{port_png}/shot.png"), Duration::from_secs(3)).unwrap();
    assert_eq!(img2.dimensions(), (16, 16));
    h2.join().unwrap();

    let listener_mjpeg = TcpListener::bind("127.0.0.1:0").unwrap();
    let port_mjpeg = listener_mjpeg.local_addr().unwrap().port();
    let h3 = thread::spawn(move || {
        let (mut sock, _) = listener_mjpeg.accept().unwrap();
        let mut req_buf = [0u8; 512];
        let _ = sock.read(&mut req_buf);
        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n--frame\r\nContent-Type: image/jpeg\r\n\r\n";
        sock.write_all(hdr.as_bytes()).unwrap();
        sock.write_all(&jpg_bytes).unwrap();
        sock.write_all(b"\r\n--frame\r\n").unwrap();
    });
    let img3 = fetch_camera_frame(&format!("http://127.0.0.1:{port_mjpeg}/video"), Duration::from_secs(3)).unwrap();
    assert_eq!(img3.dimensions(), (16, 16));
    h3.join().unwrap();
}

#[test]
fn synthesize_presets_prefers_zero_hiz_and_builds_net_names() {
    let drive = |state| vec![
        LedPinDrive { chip: "gpiochip2".into(), line: 9, state: PinDriveState::High, duty: None },
        LedPinDrive { chip: "gpiochip2".into(), line: 14, state, duty: None },
    ];
    let obs = vec![
        (LedGroup::Net, "green".to_string(), drive(PinDriveState::Hiz)),
        (LedGroup::Net, "green".to_string(), drive(PinDriveState::Low)),
        (
            LedGroup::Net,
            "off".to_string(),
            vec![
                LedPinDrive { chip: "gpiochip2".into(), line: 9, state: PinDriveState::Low, duty: None },
                LedPinDrive { chip: "gpiochip2".into(), line: 14, state: PinDriveState::Low, duty: None },
            ],
        ),
    ];
    let presets = synthesize_presets_from_vision(&obs, false);
    assert_eq!(presets.len(), 2);
    assert_eq!(presets[0].name, "net_green");
    assert_eq!(presets[0].pins[1].state, PinDriveState::Low);
    assert_eq!(presets[1].name, "net_off");
}
