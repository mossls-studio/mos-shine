// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 MOSSLS

//! EffectCraft API 2 manifest and flat parameter parsing for `mos_射光` (`mos.shine`).

use crate::engine::{self, ColorizeMode, Params, SourceChannel, TransferMode};
use serde_json::{json, Value};

pub const EFFECT_ID: &str = "mos.shine";
#[cfg_attr(not(test), allow(dead_code))]
pub const FLAT_LEN: usize = 31;

// Flat parameter indices (31 f64 values total)
pub const I_SOURCE_POINT_X: usize = 0;
pub const I_SOURCE_POINT_Y: usize = 1;
pub const I_RAY_LENGTH: usize = 2;
pub const I_BOOST_LIGHT: usize = 3;
pub const I_SHINE_OPACITY: usize = 4;

pub const I_SOURCE_CHANNEL: usize = 5;
pub const I_THRESHOLD: usize = 6;
pub const I_THRESHOLD_SOFTNESS: usize = 7;

pub const I_RAY_FALLOFF: usize = 8;
pub const I_SAMPLES: usize = 9;
pub const I_SHIMMER_AMOUNT: usize = 10;
pub const I_SHIMMER_SPEED: usize = 11;
pub const I_SHIMMER_DETAIL: usize = 12;
pub const I_SHIMMER_PHASE: usize = 13;

pub const I_COLORIZE_MODE: usize = 14;
pub const I_COLOR_HIGHLIGHTS_R: usize = 15;
pub const I_COLOR_HIGHLIGHTS_G: usize = 16;
pub const I_COLOR_HIGHLIGHTS_B: usize = 17;
#[allow(dead_code)]
pub const I_COLOR_HIGHLIGHTS_A: usize = 18;
pub const I_COLOR_MIDTONES_R: usize = 19;
pub const I_COLOR_MIDTONES_G: usize = 20;
pub const I_COLOR_MIDTONES_B: usize = 21;
#[allow(dead_code)]
pub const I_COLOR_MIDTONES_A: usize = 22;
pub const I_COLOR_SHADOWS_R: usize = 23;
pub const I_COLOR_SHADOWS_G: usize = 24;
pub const I_COLOR_SHADOWS_B: usize = 25;
#[allow(dead_code)]
pub const I_COLOR_SHADOWS_A: usize = 26;
pub const I_COLOR_GAMMA: usize = 27;

pub const I_TRANSFER_MODE: usize = 28;
pub const I_RAYS_ONLY: usize = 29;
pub const I_MIX: usize = 30;

pub fn manifest() -> Value {
    json!({
        "api": 2,
        "id": EFFECT_ID,
        "name": "mos_射光",
        "category": "MOS 光效",
        "version": "1.0.0",
        "author": "MOSSLS",
        "description": "体积放射光束 / 丁达尔射线插件：支持亮度、透明通道、RGB 与明度源提取及软膝阈值，多遍几何径向积分消除带状伪影，周期极坐标闪烁噪声、三色坡与预设着色、混合模式与自动边界扩展。",
        "params": [
            // Main controls
            {"id": "source_point", "name": "光源中心", "type": "point", "default": [0.5, 0.35]},
            {"id": "ray_length", "name": "射线长度 %", "type": "slider", "default": 35.0, "min": 0.0, "max": 100.0, "sliderMax": 80.0, "decimals": 1},
            {"id": "boost_light", "name": "光束增强", "type": "slider", "default": 1.2, "min": 0.0, "max": 10.0, "sliderMax": 5.0, "decimals": 2},
            {"id": "shine_opacity", "name": "射线不透明度 %", "type": "slider", "default": 100.0, "min": 0.0, "max": 100.0, "decimals": 1},

            // Source Extraction
            {"id": "source_channel", "name": "源通道", "type": "popup", "options": ["亮度 (Luminance)", "透明通道 (Alpha)", "RGB 色彩", "明度 (Lightness)"], "default": 0, "group": "源提取"},
            {"id": "threshold", "name": "提取阈值 %", "type": "slider", "default": 20.0, "min": 0.0, "max": 100.0, "decimals": 1, "group": "源提取"},
            {"id": "threshold_softness", "name": "阈值柔化 %", "type": "slider", "default": 25.0, "min": 0.0, "max": 100.0, "decimals": 1, "group": "源提取"},

            // Rays & Shimmer
            {"id": "ray_falloff", "name": "射线衰减", "type": "slider", "default": 1.6, "min": 0.1, "max": 5.0, "sliderMax": 3.5, "decimals": 2, "group": "射线与闪烁"},
            {"id": "samples", "name": "采样精度", "type": "slider", "default": 64, "min": 16, "max": 128, "sliderMax": 96, "integer": true, "decimals": 0, "group": "射线与闪烁"},
            {"id": "shimmer_amount", "name": "闪烁强度 %", "type": "slider", "default": 0.0, "min": 0.0, "max": 100.0, "decimals": 1, "group": "射线与闪烁"},
            {"id": "shimmer_speed", "name": "闪烁速度", "type": "slider", "default": 1.0, "min": -10.0, "max": 10.0, "sliderMin": -5.0, "sliderMax": 5.0, "decimals": 2, "group": "射线与闪烁"},
            {"id": "shimmer_detail", "name": "闪烁细节 %", "type": "slider", "default": 40.0, "min": 1.0, "max": 100.0, "decimals": 1, "group": "射线与闪烁"},
            {"id": "shimmer_phase", "name": "闪烁相位", "type": "angle", "default": 0.0, "group": "射线与闪烁"},

            // Colorize
            {
                "id": "colorize_mode",
                "name": "着色模式",
                "type": "popup",
                "options": [
                    "无 (原色)",
                    "单色着色 (1-Color)",
                    "三色渐变 (3-Color)",
                    "预设: 闪电 (Electric)",
                    "预设: 火焰 (Fire)",
                    "预设: 日落 (Sunset)",
                    "预设: 青蓝 (Cyan)"
                ],
                "default": 0,
                "group": "着色"
            },
            {"id": "color_highlights", "name": "高光颜色", "type": "color", "default": [1.0, 0.96, 0.82, 1.0], "group": "着色"},
            {"id": "color_midtones", "name": "中间调颜色", "type": "color", "default": [1.0, 0.58, 0.16, 1.0], "group": "着色"},
            {"id": "color_shadows", "name": "阴影颜色", "type": "color", "default": [0.22, 0.08, 0.03, 1.0], "group": "着色"},
            {"id": "color_gamma", "name": "色阶伽马", "type": "slider", "default": 1.0, "min": 0.2, "max": 3.0, "sliderMax": 2.2, "decimals": 2, "group": "着色"},

            // Composite & Output
            {"id": "transfer_mode", "name": "混合模式", "type": "popup", "options": ["相加 (Add)", "滤色 (Screen)", "正常 (Normal)"], "default": 0, "group": "合成与输出"},
            {"id": "rays_only", "name": "仅显示射线", "type": "checkbox", "default": false, "group": "合成与输出"},
            {"id": "mix", "name": "总体混合 %", "type": "slider", "default": 100.0, "min": 0.0, "max": 100.0, "decimals": 1, "group": "合成与输出"}
        ]
    })
}

#[inline]
fn get_f(flat: &[f64], idx: usize, default: f32) -> f32 {
    flat.get(idx)
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(default)
}

#[inline]
fn get_b(flat: &[f64], idx: usize, default: bool) -> bool {
    flat.get(idx)
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v >= 0.5)
        .unwrap_or(default)
}

#[inline]
fn get_i(flat: &[f64], idx: usize, default: i32) -> i32 {
    flat.get(idx)
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v.round() as i32)
        .unwrap_or(default)
}

pub fn parse_params(
    flat: &[f64],
    _texts: &[String],
    origin: [f64; 2],
    layer_size: [f64; 2],
    scale: f64,
) -> Params {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let default_sx = (origin[0] + layer_size[0] * s * 0.5) as f32;
    let default_sy = (origin[1] + layer_size[1] * s * 0.35) as f32;

    Params {
        source_point: [
            get_f(flat, I_SOURCE_POINT_X, default_sx),
            get_f(flat, I_SOURCE_POINT_Y, default_sy),
        ],
        ray_length: get_f(flat, I_RAY_LENGTH, 35.0),
        boost_light: get_f(flat, I_BOOST_LIGHT, 1.2),
        shine_opacity: get_f(flat, I_SHINE_OPACITY, 100.0),

        source_channel: SourceChannel::from_index(get_i(flat, I_SOURCE_CHANNEL, 0)),
        threshold: get_f(flat, I_THRESHOLD, 20.0),
        threshold_softness: get_f(flat, I_THRESHOLD_SOFTNESS, 25.0),

        ray_falloff: get_f(flat, I_RAY_FALLOFF, 1.6),
        samples: get_i(flat, I_SAMPLES, 64),
        shimmer_amount: get_f(flat, I_SHIMMER_AMOUNT, 0.0),
        shimmer_speed: get_f(flat, I_SHIMMER_SPEED, 1.0),
        shimmer_detail: get_f(flat, I_SHIMMER_DETAIL, 40.0),
        shimmer_phase: get_f(flat, I_SHIMMER_PHASE, 0.0),

        colorize_mode: ColorizeMode::from_index(get_i(flat, I_COLORIZE_MODE, 0)),
        color_highlights: [
            get_f(flat, I_COLOR_HIGHLIGHTS_R, 1.0),
            get_f(flat, I_COLOR_HIGHLIGHTS_G, 0.96),
            get_f(flat, I_COLOR_HIGHLIGHTS_B, 0.82),
        ],
        color_midtones: [
            get_f(flat, I_COLOR_MIDTONES_R, 1.0),
            get_f(flat, I_COLOR_MIDTONES_G, 0.58),
            get_f(flat, I_COLOR_MIDTONES_B, 0.16),
        ],
        color_shadows: [
            get_f(flat, I_COLOR_SHADOWS_R, 0.22),
            get_f(flat, I_COLOR_SHADOWS_G, 0.08),
            get_f(flat, I_COLOR_SHADOWS_B, 0.03),
        ],
        color_gamma: get_f(flat, I_COLOR_GAMMA, 1.0),

        transfer_mode: TransferMode::from_index(get_i(flat, I_TRANSFER_MODE, 0)),
        rays_only: get_b(flat, I_RAYS_ONLY, false),
        mix: get_f(flat, I_MIX, 100.0),
    }
}

#[allow(dead_code)]
pub fn padding_from_flat(flat: &[f64], scale: f64) -> u32 {
    padding_from_flat_with_size(flat, [1920.0, 1080.0], scale)
}

pub fn padding_from_flat_with_size(flat: &[f64], layer_size: [f64; 2], scale: f64) -> u32 {
    let params = parse_params(flat, &[], [0.0, 0.0], layer_size, scale);
    engine::padding(&params, layer_size, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn manifest_is_valid_api2_and_matches_flat_len() {
        let m = manifest();
        assert_eq!(m["api"], 2);
        assert_eq!(m["id"], EFFECT_ID);
        let params = m["params"].as_array().expect("params array");
        assert_eq!(params.len(), 21);

        let mut seen = HashSet::new();
        let mut flat_slots = 0usize;
        for p in params {
            let id = p["id"].as_str().unwrap();
            assert!(seen.insert(id), "duplicate id {id}");
            assert!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            match p["type"].as_str().unwrap() {
                "slider" => {
                    let min = p["min"].as_f64().unwrap();
                    let def = p["default"].as_f64().unwrap();
                    let max = p["max"].as_f64().unwrap();
                    assert!(min <= def && def <= max, "bad slider range on {id}");
                    if let (Some(smin), Some(smax)) = (
                        p.get("sliderMin").and_then(Value::as_f64),
                        p.get("sliderMax").and_then(Value::as_f64),
                    ) {
                        assert!(smin <= smax, "bad sliderMin/Max on {id}");
                    }
                    flat_slots += 1;
                }
                "angle" | "checkbox" | "layer" => flat_slots += 1,
                "popup" => {
                    let opts = p["options"].as_array().unwrap();
                    let def = p["default"].as_u64().unwrap() as usize;
                    assert!(def < opts.len(), "bad popup default on {id}");
                    flat_slots += 1;
                }
                "point" => flat_slots += 2,
                "point3" => flat_slots += 3,
                "color" => flat_slots += 4,
                "text" | "hidden" => {}
                other => panic!("unexpected param type {other}"),
            }
        }
        assert_eq!(flat_slots, FLAT_LEN);
    }

    #[test]
    fn i18n_covers_all_manifest_entries() {
        let m = manifest();
        let i18n: Value = serde_json::from_str(include_str!("i18n.json")).unwrap();
        for key in ["category", "name", "description"] {
            assert!(i18n[key]["zh"].as_str().unwrap().len() > 0);
            assert!(i18n[key]["en"].as_str().unwrap().len() > 0);
        }
        for p in m["params"].as_array().unwrap() {
            let id = p["id"].as_str().unwrap();
            let entry = &i18n["params"][id];
            assert!(entry["name"]["zh"].as_str().is_some(), "missing zh for {id}");
            assert!(entry["name"]["en"].as_str().is_some(), "missing en for {id}");
            if let Some(opts) = p.get("options").and_then(Value::as_array) {
                assert_eq!(entry["options"]["zh"].as_array().unwrap().len(), opts.len());
                assert_eq!(entry["options"]["en"].as_array().unwrap().len(), opts.len());
            }
            if let Some(g) = p.get("group").and_then(Value::as_str) {
                assert!(i18n["groups"][g]["zh"].as_str().is_some(), "missing group zh for {g}");
                assert!(i18n["groups"][g]["en"].as_str().is_some(), "missing group en for {g}");
            }
        }
    }
}
