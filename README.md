# mos_射光 / mos_shine

EffectCraft 外部效果辅助程序（`mos.shine`，分类 `MOS 光效 / MOS Light`）。

- 对应 AE 原插件：Shine (`tc Shine`)
- 当前版本：**v1.0.0**（Helper Protocol v1 / Plug-in API 2，支持 `padding: true`）
- 效果能力：Trapcode Shine 风格 2D 体积放射光束 / 丁达尔射线：
  - **源通道提取**：`Luminance` / `Alpha` / `RGB` / `Lightness`，配 HDR 友好软膝阈值 (`threshold`, `threshold_softness`)
  - **高速精确径向积分**：多遍几何径向 zoom-blur 金字塔（指数衰减精确等价，按 `samples` 调节有效采样 `64–1296`）+ 首遍确定性交错空间抖动消除带状伪影
  - **周期极坐标闪烁噪声**：基于单位圆 3D fBm，2π 无缝周期，随 `time` 与 `shimmer_speed` 动态变化 (`shimmer_amount`, `shimmer_detail`, `shimmer_phase`)
  - **多色着色坡**：`None (Original)` / `1-Color Tint` / `3-Color (H-M-S)` / `Electric` / `Fire` / `Sunset` / `Cyan`，含 `color_gamma`
  - **混合与输出**：`Add` / `Screen` / `Normal`（支持 HDR 预乘 RGBA `f32`）、`rays_only`、`shine_opacity`、`mix`
  - **自动边界扩展**：根据 `ray_length` 与 `scale` 自动计算 `padding`（1x 上限 `512 px`）

## 目录结构

```text
mos_射光/
  helper/
    Cargo.toml          Rust crate（仅使用固定离线依赖）
    src/engine.rs       纯 Rust 渲染引擎（无 serde_json / std::io / lang 依赖）
    src/manifest.rs     API 2 manifest 与 flat 参数解析
    src/lang.rs         mos-suite.json 双语本地化加载器
    src/i18n.json       zh/en 完整翻译表
    src/main.rs         Helper Protocol v1 协议壳
  tools/test_helper.py  双语 manifest、渲染数值断言、1080p 测速与 effectcraft-cli 端到端测试
  tests/                测试输出目录（tests/out/ 不入库）
```

## 参数概览（21 参数 / 31 flat f64 槽位）

- 主参数：`source_point`、`ray_length`、`boost_light`、`shine_opacity`
- 源提取：`source_channel`、`threshold`、`threshold_softness`
- 射线与闪烁：`ray_falloff`、`samples`、`shimmer_amount`、`shimmer_speed`、`shimmer_detail`、`shimmer_phase`
- 着色：`colorize_mode`、`color_highlights`、`color_midtones`、`color_shadows`、`color_gamma`
- 合成与输出：`transfer_mode`、`rays_only`、`mix`

## 构建与测试

```bash
cargo test --manifest-path helper/Cargo.toml --offline
cargo build --release --manifest-path helper/Cargo.toml --offline
cp helper/target/release/effectcraft-helper-mos-shine dist/effectcraft-helper-mos-shine
chmod +x dist/effectcraft-helper-mos-shine
python3 tools/test_helper.py dist/effectcraft-helper-mos-shine
```

## 许可

Apache-2.0，见 `LICENSE`。
