//! Geometry in device-independent pixels, shared by painting, the native
//! search field and hit testing. The overlay always uses the base wheel.
pub const WIDTH: i32 = 1020;
pub const HEIGHT: i32 = 710;
pub const OVERLAY_WIDTH: i32 = 432;
pub const OVERLAY_HEIGHT: i32 = 576;
const CX: f32 = 786.;
const CY: f32 = 271.;
const RADIUS: f32 = 181.;
pub const ROW_Y: f32 = 202.;
const ROW_H: f32 = 44.;
const CLEAR_SEARCH: [f32; 4] = [331., 108., 45., 46.];
const FILTER: [f32; 4] = [386., 108., 145., 46.];
pub const MARKS: [f32; 4] = [29., 160., 131., 33.];
const APPLY: [f32; 4] = [798., 20., 190., 40.];
const NEXT: [f32; 4] = [602., 20., 178., 40.];
const USE_ALL: [f32; 4] = [417., 611., 114., 39.];
pub const INNER_RADIUS: f32 = 79.;
const SETTINGS: [f32; 4] = [481., 20., 103., 40.];
const ADD: [f32; 4] = [441., 160., 90., 33.];
const CATEGORIES: [f32; 4] = [260., 160., 83., 33.];
const FILES: [f32; 4] = [169., 160., 83., 33.];
const PRESETS: [f32; 4] = [351., 160., 82., 33.];

pub fn inside([x, y, w, h]: [f32; 4], px: f32, py: f32) -> bool {
    (x..x + w).contains(&px) && (y..y + h).contains(&py)
}

fn offset([x, y, w, h]: [f32; 4], dx: f32, dy: f32) -> [f32; 4] {
    [x + dx, y + dy, w, h]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub rows: usize,
    pub row_height: f32,
    pub list_width: f32,
    pub search: [f32; 4],
    pub clear: [f32; 4],
    pub filter: [f32; 4],
    pub files: [f32; 4],
    pub categories: [f32; 4],
    pub presets: [f32; 4],
    pub add: [f32; 4],
    pub settings: [f32; 4],
    pub next: [f32; 4],
    pub apply: [f32; 4],
    pub use_all: [f32; 4],
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub(crate) preview: [f32; 4],
}

impl Default for Layout {
    fn default() -> Self {
        Self::new(WIDTH, HEIGHT, 96)
    }
}

impl Layout {
    pub fn new(width: i32, height: i32, dpi: u32) -> Self {
        let (w, h) = (width.max(1) as f32, height.max(1) as f32);
        let scale = (dpi.max(1) as f32 / 96.)
            .min(w / WIDTH as f32)
            .min(h / HEIGHT as f32);
        let width = (w / scale).max(WIDTH as f32);
        let height = (h / scale).max(HEIGHT as f32);
        let dx = width - WIDTH as f32;
        let dy = height - HEIGHT as f32;
        let left = (dx * 0.65).round().min(dx);
        let right = dx - left;
        let list_height = 396. + dy;
        let rows = (list_height / ROW_H).floor() as usize;
        let card_growth = (dy * 0.25).min(100.);
        let wheel_growth = dy - card_growth;
        Self {
            scale,
            width,
            height,
            rows,
            row_height: list_height / rows as f32,
            list_width: 502. + left,
            search: [106., 118., 221. + left, 27.],
            clear: offset(CLEAR_SEARCH, left, 0.),
            filter: offset(FILTER, left, 0.),
            files: offset(FILES, left, 0.),
            categories: offset(CATEGORIES, left, 0.),
            presets: offset(PRESETS, left, 0.),
            add: offset(ADD, left, 0.),
            settings: offset(SETTINGS, dx, 0.),
            next: offset(NEXT, dx, 0.),
            apply: offset(APPLY, dx, 0.),
            use_all: offset(USE_ALL, left, dy),
            cx: CX + left + right / 2.,
            cy: CY + wheel_growth / 2.,
            radius: RADIUS + wheel_growth.min(right) / 2.,
            preview: [
                584. + left,
                466. + wheel_growth,
                407. + right,
                184. + card_growth,
            ],
        }
    }

    pub fn pixels(self, value: f32) -> i32 {
        (self.scale * value).round() as i32
    }

    pub fn search_pixels(self) -> [i32; 4] {
        let [x, y, w, h] = self.search;
        let (left, top) = (self.pixels(x), self.pixels(y));
        [
            left,
            top,
            self.pixels(x + w) - left,
            self.pixels(y + h) - top,
        ]
    }

    pub fn logical(self, x: i16, y: i16) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }

    pub fn row_index(self, x: f32, y: f32) -> Option<usize> {
        let bounds = [
            29.,
            ROW_Y,
            self.list_width,
            self.rows as f32 * self.row_height,
        ];
        if !inside(bounds, x, y) {
            return None;
        }
        let row = ((y - ROW_Y) / self.row_height) as usize;
        (row < self.rows).then_some(row)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_and_wheel_stay_in_bounds() {
        for (w, h) in [
            (816, 568),
            (1020, 710),
            (1235, 827),
            (1530, 1065),
            (1920, 1080),
            (1080, 1600),
            (3440, 1440),
            (3840, 2160),
        ] {
            for dpi in [96, 120, 144, 168, 192] {
                let l = Layout::new(w, h, dpi);
                assert_eq!((l.pixels(l.width), l.pixels(l.height)), (w, h));
                assert!(l.rows >= 9 && l.row_height >= 44.);
                let [x, y, width, height] = l.search_pixels();
                assert!(
                    x > 0
                        && y > 0
                        && x + width < l.pixels(l.clear[0])
                        && y + height < l.pixels(154.)
                );
                assert!(l.clear[0] + l.clear[2] < l.filter[0]);
                assert!(l.cx - l.radius > l.list_width + 58.);
                assert!(l.cx + l.radius < l.width && l.cy - l.radius > 79.);
                assert!(l.cy + l.radius < l.preview[1]);
                assert!(l.preview[1] + l.preview[3] < l.height - 46.);
                assert!(l.use_all[1] > ROW_Y + l.rows as f32 * l.row_height);
                assert!(l.use_all[1] + l.use_all[3] < l.height - 46.);
                for bounds in [
                    l.filter,
                    l.next,
                    l.apply,
                    l.add,
                    l.files,
                    l.categories,
                    l.settings,
                    l.presets,
                    l.use_all,
                ] {
                    let [x, y, width, height] = bounds;
                    assert!(x + width < l.width && y + height < l.height);
                    let (x, y) = l.logical(
                        l.pixels(x + width / 2.) as i16,
                        l.pixels(y + height / 2.) as i16,
                    );
                    assert!(inside(bounds, x, y));
                }
                for row in 0..l.rows {
                    let y = ROW_Y + (row as f32 + 0.5) * l.row_height;
                    let (x, y) = l.logical(l.pixels(l.list_width + 25.) as i16, l.pixels(y) as i16);
                    assert_eq!(l.row_index(x, y), Some(row));
                }
                assert!(l.row_index(400., l.height - 110.).is_none());
            }
        }
    }

    #[test]
    fn extra_space_expands_content_and_dpi_preserves_proportions() {
        let base = Layout::default();
        let double = Layout::new(2040, 1420, 192);
        assert_eq!(base.rows, 9);
        assert_eq!(double.scale, 2.);
        assert_eq!(double.search_pixels(), base.search_pixels().map(|n| n * 2));
        assert_eq!(double.rows, base.rows);
        let wide = Layout::new(1440, 900, 96);
        assert_eq!(wide.rows, 13);
        assert!(wide.search[2] > base.search[2]);
        assert!(wide.list_width > base.list_width);
        assert!(wide.radius > base.radius);
    }
}
