use crate::{View, layout::*, palette::*};
use std::{collections::HashMap, f32::consts::TAU};
use vtt_core::ALL;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC,
        },
    },
    core::{Result, w},
};
use windows_numerics::{Matrix3x2, Vector2};

fn color(rgb: u32) -> D2D1_COLOR_F {
    let part = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: part(16),
        g: part(8),
        b: part(0),
        a: 1.,
    }
}
fn rect([left, top, w, h]: [f32; 4]) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}
pub struct Renderer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    formats: HashMap<(u8, bool, bool), IDWriteTextFormat>,
}
impl Renderer {
    pub fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                ..Default::default()
            })?;
            let brush = target.CreateSolidColorBrush(&color(INK), None)?;
            Ok(Self {
                d2d,
                dwrite,
                target,
                brush,
                formats: HashMap::new(),
            })
        }
    }

    fn ink(&self, tint: u32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(tint)) };
        &self.brush
    }

    fn fill(&self, bounds: [f32; 4], tint: u32) {
        unsafe { self.target.FillRectangle(&rect(bounds), self.ink(tint)) }
    }

    fn label(
        &mut self,
        bounds: [f32; 4],
        text: &str,
        size: u8,
        tint: u32,
        center: bool,
    ) -> Result<()> {
        let bold = size >= 16 || tint == MINT;
        let key = (size, bold, center);
        let format = match self.formats.get(&key) {
            Some(format) => format.clone(),
            None => unsafe {
                let f = self.dwrite.CreateTextFormat(
                    w!("Microsoft YaHei UI"),
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size as f32,
                    w!("zh-CN"),
                )?;
                f.SetTextAlignment(if center {
                    DWRITE_TEXT_ALIGNMENT_CENTER
                } else {
                    DWRITE_TEXT_ALIGNMENT_LEADING
                })?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                self.formats.insert(key, f.clone());
                f
            },
        };
        let end = text.char_indices().nth(512).map_or(text.len(), |(i, _)| i);
        let content: Vec<_> = text[..end].encode_utf16().collect();
        unsafe {
            self.target.DrawText(
                &content,
                &format,
                &rect(bounds),
                self.ink(tint),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        }
        Ok(())
    }

    /// # Safety
    /// The caller owns a valid paint DC and keeps it alive through EndDraw.
    pub unsafe fn draw(
        &mut self,
        dc: HDC,
        area: RECT,
        view: &View,
        layout: Option<Layout>,
    ) -> Result<()> {
        let (scale, dx, dy) = if let Some(main) = layout {
            (main.scale, 0., 0.)
        } else {
            let scale = (area.right as f32 / OVERLAY_WIDTH as f32)
                .min(area.bottom as f32 / OVERLAY_HEIGHT as f32);
            (scale, -570., -80.)
        };
        unsafe {
            self.target.BindDC(dc, &area)?;
            self.target.SetDpi(scale * 96., scale * 96.);
            self.target.BeginDraw();
            self.target.SetTransform(&Matrix3x2 {
                M11: 1.,
                M22: 1.,
                M31: dx,
                M32: dy,
                ..Default::default()
            });
            self.target
                .Clear(Some(&color(if layout.is_none() { 0xff00ff } else { BG })));
        }
        let result = if let Some(main) = layout {
            self.contents(view, main)
        } else {
            let overlay = Layout::default();
            unsafe {
                let ellipse = D2D1_ELLIPSE {
                    point: Vector2 {
                        X: overlay.cx,
                        Y: overlay.cy,
                    },
                    radiusX: 80.,
                    radiusY: 80.,
                };
                self.target.FillEllipse(&ellipse, self.ink(BG));
                self.target.DrawEllipse(&ellipse, self.ink(LINE), 1.5, None);
            }
            self.wheel(view, overlay, true)
        };
        unsafe { self.target.EndDraw(None, None) }?;
        result
    }

    fn contents(&mut self, view: &View, layout: Layout) -> Result<()> {
        let left = layout.list_width - 502.;
        let dy = layout.height - HEIGHT as f32;
        self.fill([28., 24., 5., 31.], ACCENT);
        self.label([46., 16., 225., 44.], "ValorantToxicTamer", 21, INK, false)?;
        self.label(
            [276., 19., 201., 40.],
            if view.enabled && view.paused {
                "两个频道已暂停"
            } else if view.enabled {
                &view.keys
            } else if view.local {
                "本地库  /  发送未启用"
            } else {
                "只读预览  /  仅模拟"
            },
            14,
            MINT,
            false,
        )?;
        if view.local {
            for (bounds, caption) in [
                (layout.settings, "设置"),
                (layout.files, "文件"),
                (layout.categories, "类别"),
                (layout.presets, "轮盘"),
                (layout.add, "＋ 新增"),
            ] {
                let is_add = bounds == layout.add;
                self.fill(bounds, if is_add { ACCENT } else { FIELD });
                self.label(bounds, caption, 14, if is_add { FIELD } else { INK }, true)?;
            }
        }
        let pause_bg = if !view.enabled {
            FIELD
        } else if view.paused {
            INK
        } else {
            ACCENT
        };
        let pause_fg = if !view.enabled { INK } else { FIELD };
        self.fill(layout.next, pause_bg);
        self.label(
            layout.next,
            if !view.enabled {
                "模拟下一条"
            } else if view.paused {
                "继续发送"
            } else {
                "暂停发送"
            },
            15,
            pause_fg,
            true,
        )?;
        let ready = view.wheel.selection(&view.session).is_some();
        self.fill(layout.apply, if ready { ACCENT } else { LINE });
        self.label(
            layout.apply,
            "应用轮盘选择",
            15,
            if ready { FIELD } else { MUTED },
            true,
        )?;
        self.fill([0., 78., layout.width, 1.], LINE);
        self.fill([560. + left, 79., 1., layout.height - 79.], LINE);
        self.label([30., 107., 71., 47.], "搜索", 16, INK, false)?;
        self.fill(
            [94., 108., left + if view.local { 282. } else { 437. }, 46.],
            FIELD,
        );
        if !view.query.is_empty() {
            self.label(layout.clear, "清除", 14, MINT, true)?;
        }
        if view.local {
            self.fill(layout.filter, FIELD);
            self.label(
                [396. + left, 108., 105., 46.],
                view.session
                    .library()
                    .category_name(&view.filter)
                    .unwrap_or("全部消息"),
                14,
                INK,
                false,
            )?;
            self.label([503. + left, 108., 22., 46.], "▾", 15, ACCENT, true)?;
        }
        if view.local && view.marked.is_empty() && !view.rows.is_empty() {
            self.fill(MARKS, FIELD);
            self.label(MARKS, &format!("{}  ▾", view.result_count()), 14, INK, true)?;
        } else if view.marked.is_empty() {
            self.label(MARKS, &view.result_count(), 15, MUTED, false)?;
        } else {
            self.fill(MARKS, ACCENT);
            self.label(
                MARKS,
                &format!("已选 {}  ▾", view.marked.len()),
                14,
                FIELD,
                true,
            )?;
        }
        let session = &view.session;
        let lib = session.library();
        let current = session.preview(1).first().copied();
        for (n, &row) in view
            .rows
            .iter()
            .skip(view.top)
            .take(layout.rows)
            .enumerate()
        {
            let m = &lib.messages[row];
            let y = ROW_Y + n as f32 * layout.row_height;
            let active = Some(row) == current;
            let middle = y + (layout.row_height - 44.) / 2.;
            self.fill(
                [29., y, layout.list_width, layout.row_height - 2.],
                if active { 0xfce8ea } else { PANEL },
            );
            if active {
                self.fill([29., y, 3., layout.row_height - 2.], ACCENT)
            }
            if view.focused_row() == Some(row) {
                unsafe {
                    self.target.DrawRectangle(
                        &rect([33., y + 1., layout.list_width - 5., layout.row_height - 4.]),
                        self.ink(MINT),
                        1.5,
                        None,
                    );
                }
            }
            if view.local {
                let selected = view.marked.contains(&row);
                self.fill(
                    [40., middle + 13., 15., 15.],
                    if selected { ACCENT } else { 0xb0a99d },
                );
                if selected {
                    self.label([40., middle + 12., 15., 16.], "✓", 13, FIELD, true)?
                } else {
                    self.fill([41., middle + 14., 13., 13.], FIELD)
                }
            }
            self.label(
                [59., middle, 42., 41.],
                &(row + 1).to_string(),
                12,
                MUTED,
                false,
            )?;
            let body = if view.filter == vtt_core::ALL {
                self.label(
                    [98., middle, 85., 41.],
                    lib.category_name(&m.category).unwrap_or(""),
                    13,
                    MINT,
                    false,
                )?;
                189.
            } else {
                98.
            };
            self.label(
                [body, middle, 518. + left - body, 41.],
                &m.text,
                view.font_size + 2,
                INK,
                false,
            )?;
        }
        if let Some(actions) = view.empty_search(layout) {
            let scope = lib.category_name(&view.filter).unwrap_or("当前类别");
            let short = if scope.chars().count() > 14 {
                format!("{scope:.13}…")
            } else {
                scope.to_owned()
            };
            self.label(
                [29., actions.clear[1] - 66., layout.list_width, 44.],
                &format!("在「{short}」中没有找到匹配的消息"),
                16,
                INK,
                true,
            )?;
            self.fill(actions.clear, FIELD);
            self.label(actions.clear, "清除关键词", 14, INK, true)?;
            if let Some(all) = actions.all {
                self.fill(all, ACCENT);
                self.label(all, "搜索全部类别", 14, FIELD, true)?;
            }
        } else if view.rows.is_empty() {
            self.label(
                [29., 222., layout.list_width, 80.],
                if view.local && lib.messages.is_empty() {
                    "点击「＋ 新增」或从「文件」导入消息"
                } else {
                    "当前类别还没有消息"
                },
                16,
                MUTED,
                true,
            )?;
        }
        if view.rows.len() > layout.rows {
            let height = layout.row_height * layout.rows as f32;
            let thumb = (height * layout.rows as f32 / view.rows.len() as f32).max(18.);
            let start = (height - thumb) * view.top as f32 / (view.rows.len() - layout.rows) as f32;
            self.fill([537. + left, ROW_Y + start, 4., thumb], 0xb0a99d);
        }
        let filtered = !session.selected().is_empty();
        let left_width = left + if filtered { 376. } else { 500. };
        self.label(
            [30., 600. + dy, left_width, 26.],
            &format!("下一条   {}", view.progress_label()),
            13,
            MINT,
            false,
        )?;
        self.label(
            [30., 625. + dy, left_width, 30.],
            current
                .map(|i| lib.messages[i].text.as_str())
                .unwrap_or("无可用消息"),
            16,
            INK,
            false,
        )?;
        if filtered {
            self.fill(layout.use_all, INK);
            self.label(layout.use_all, "切回全部消息", 14, FIELD, true)?;
        }
        self.fill([0., 664. + dy, layout.width, 46.], PANEL);
        let mode = view.mode_label();
        if view.status.chars().count() > 35 || mode.chars().count() > 28 {
            self.label(
                [30., 664. + dy, layout.width - 60., 23.],
                &view.status,
                14,
                MUTED,
                false,
            )?;
            self.label(
                [30., 687. + dy, layout.width - 60., 23.],
                &mode,
                14,
                MINT,
                false,
            )?;
        } else {
            self.label(
                [30., 664. + dy, 518. + left, 46.],
                &view.status,
                14,
                MUTED,
                false,
            )?;
            self.label(
                [584. + left, 664. + dy, layout.preview[2], 46.],
                &mode,
                14,
                MINT,
                false,
            )?;
        }
        self.wheel(view, layout, false)
    }

    fn wheel(&mut self, view: &View, layout: Layout, overlay: bool) -> Result<()> {
        let polar = |r: f32, angle: f32| Vector2 {
            X: layout.cx + r * angle.sin(),
            Y: layout.cy - r * angle.cos(),
        };
        let draft = &view.wheel;
        let session = &view.session;
        let lib = session.library();
        let step = TAU / draft.options.len() as f32;
        for (i, id) in draft.options.iter().enumerate() {
            let angle = step * i as f32;
            let disabled = if id == ALL {
                draft.sorting
            } else {
                !session.available(id)
            };
            let hovered = draft.hover == Some(i) && !disabled;
            let active = !draft.sorting
                && if id == ALL {
                    session.selected().is_empty()
                } else {
                    session.selected().iter().any(|selected| selected == id)
                };
            let start = angle - step / 2. + 0.012;
            let end = angle + step / 2. - 0.012;
            let points: Vec<_> = (0..=64)
                .map(|j| polar(layout.radius, start + (end - start) * j as f32 / 64.))
                .chain((0..=64).map(|j| polar(INNER_RADIUS, end - (end - start) * j as f32 / 64.)))
                .collect();
            unsafe {
                let sector = self.d2d.CreatePathGeometry()?;
                let sink = sector.Open()?;
                sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&points[1..]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                self.target.FillGeometry(
                    &sector,
                    self.ink(if hovered {
                        ACCENT
                    } else if disabled {
                        BG
                    } else if active {
                        INK
                    } else {
                        FIELD
                    }),
                    None,
                );
                self.target.DrawGeometry(
                    &sector,
                    self.ink(if hovered {
                        0xd42838
                    } else if active {
                        INK
                    } else if disabled {
                        LINE
                    } else {
                        0xb8b1a5
                    }),
                    if hovered { 2.2 } else { 1.1 },
                    None,
                );
            }
            let p = polar((layout.radius + INNER_RADIUS) / 2., angle);
            let order = if draft.sorting {
                &draft.order[..]
            } else {
                session.selected()
            };
            let mark = (draft.sorting || order.len() > 1)
                .then(|| order.iter().position(|item| item == id))
                .flatten();
            self.label(
                [
                    p.X - 49.,
                    p.Y - 16. - if mark.is_some() { 10. } else { 0. },
                    98.,
                    32.,
                ],
                lib.category_name(id).unwrap_or(""),
                16,
                if disabled {
                    MUTED
                } else if hovered || active {
                    FIELD
                } else {
                    INK
                },
                true,
            )?;
            if let Some(pos) = mark {
                self.label(
                    [p.X - 18., p.Y + 3., 36., 22.],
                    &(pos + 1).to_string(),
                    15,
                    if hovered { FIELD } else { ACCENT },
                    true,
                )?;
            }
        }
        self.label(
            [layout.cx - 78., layout.cy - 38., 156., 28.],
            match draft.selection(session) {
                Some([]) => "全部消息",
                Some([_]) => "锁定单类",
                Some(_) => "交替发送",
                None if draft.sorting => "至少选择 2 类",
                None if draft.hover.is_some() => "暂无消息",
                None => "类别轮盘",
            },
            16,
            INK,
            true,
        )?;
        self.label(
            [layout.cx - 76., layout.cy - 7., 152., 22.],
            "左键加入 · 右键移除",
            13,
            MUTED,
            true,
        )?;
        self.label(
            [layout.cx - 76., layout.cy + 16., 152., 22.],
            if overlay && draft.selection(session).is_none() {
                "松开 Alt 取消"
            } else if overlay {
                "松开 Alt 确认"
            } else if draft.sorting && draft.order.len() < 2 {
                "Esc 取消排序"
            } else {
                "回车确认 · Esc 取消"
            },
            13,
            MUTED,
            true,
        )?;
        let (subtitle, rows) = view.wheel_preview(overlay);
        if overlay && rows.is_empty() {
            return Ok(());
        }
        let [px, py, pw, ph] = layout.preview;
        let line_height = (ph - 44.) / 5.;
        self.fill(layout.preview, PANEL);
        unsafe {
            self.target
                .DrawRectangle(&rect(layout.preview), self.ink(LINE), 1., None);
        }
        self.label(
            [px + 16., py + 3., 180., 35.],
            "接下来 5 条",
            16,
            INK,
            false,
        )?;
        self.label(
            [px + 179., py + 4., pw - 197., 33.],
            subtitle,
            13,
            MINT,
            false,
        )?;
        if rows.is_empty() {
            let hint = if draft.sorting {
                "左键加入下一个类别，或按 Esc 取消"
            } else if lib.messages.is_empty() {
                "添加消息后可在这里预览"
            } else {
                "请选择有消息的类别或切回全部消息"
            };
            self.label([px + 16., py + 64., pw - 33., 64.], hint, 15, MUTED, true)?;
        }
        for (index, row) in rows.into_iter().enumerate() {
            let m = &lib.messages[row];
            let y = py + 39. + index as f32 * line_height;
            self.fill([px + 16., y, pw - 33., 1.], LINE);
            self.label(
                [px + 17., y, 24., line_height],
                &(index + 1).to_string(),
                13,
                if index == 0 { ACCENT } else { MUTED },
                false,
            )?;
            self.label(
                [px + 43., y, 81., line_height],
                lib.category_name(&m.category).unwrap_or(""),
                13,
                MUTED,
                false,
            )?;
            self.label(
                [px + 128., y, pw - 145., line_height],
                &m.text,
                14,
                INK,
                false,
            )?;
        }
        Ok(())
    }
}
