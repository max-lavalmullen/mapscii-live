use crate::geo::{format_distance, format_duration};
use crate::providers::{PlaceResult, ProviderId, ProviderStatus, ProviderSummary};
use crate::renderer::ActiveRoute;
use std::fmt::Write as _;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const RESET: &str = "\x1B[0m";
const BOLD: &str = "\x1B[1m";
const DIM: &str = "\x1B[2m";

#[derive(Debug, Clone)]
pub enum ModalState {
    Search {
        query: String,
        results: Vec<PlaceResult>,
        selected_index: usize,
        message: String,
    },
    Directions {
        field: usize, // 0 = origin, 1 = destination
        origin_text: String,
        dest_text: String,
        mode: String,
        message: String,
    },
    Help,
}

#[derive(Debug, Clone)]
pub enum HitAction {
    ToggleDropdown,
    SelectProvider(ProviderId),
    OpenSetup,
    PickSearchResult(usize),
}

#[derive(Debug, Clone)]
pub struct HitTarget {
    pub action: HitAction,
    pub left: u16,
    pub right: u16,
    pub top: u16,
    pub bottom: u16,
}

pub struct OverlayState<'a> {
    pub cols: u16,
    pub rows: u16,
    pub active_id: ProviderId,
    pub active_status: &'a ProviderStatus,
    pub providers: &'a [ProviderSummary],
    pub dropdown_open: bool,
    pub dropdown_index: usize,
    pub live_loading: bool,
    pub modal: Option<&'a ModalState>,
    pub route: Option<&'a ActiveRoute>,
    pub units: &'a str,
}

pub struct Overlay {
    pub hit_targets: Vec<HitTarget>,
}

impl Overlay {
    pub fn new() -> Self {
        Self {
            hit_targets: Vec::new(),
        }
    }

    pub fn render(&mut self, state: &OverlayState<'_>) -> String {
        self.hit_targets.clear();
        if state.cols < 20 || state.rows < 8 {
            return String::new();
        }
        let mut out = String::with_capacity(1024);
        self.render_provider_pill(&mut out, state);
        if state.dropdown_open {
            self.render_provider_dropdown(&mut out, state);
        }
        if state.route.is_some() && state.modal.is_none() {
            self.render_route_banner(&mut out, state);
        }
        if let Some(modal) = state.modal {
            match modal {
                ModalState::Search { .. } => self.render_search_modal(&mut out, state, modal),
                ModalState::Directions { .. } => {
                    self.render_directions_modal(&mut out, state, modal)
                }
                ModalState::Help => self.render_help_modal(&mut out, state),
            }
        }
        out.push_str(RESET);
        out
    }

    /// Hit-test a 1-based terminal click (col, row).
    pub fn hit_test(&self, col: u16, row: u16) -> Option<HitAction> {
        for t in self.hit_targets.iter().rev() {
            if row >= t.top && row <= t.bottom && col >= t.left && col <= t.right {
                return Some(t.action.clone());
            }
        }
        None
    }

    fn render_provider_pill(&mut self, out: &mut String, state: &OverlayState<'_>) {
        let dot = if state.active_status.ready {
            "\x1B[38;5;46m●\x1B[38;5;255m"
        } else {
            "\x1B[38;5;214m○\x1B[38;5;255m"
        };
        let arrow = if state.dropdown_open { "▴" } else { "▾" };
        let live_tag = if state.live_loading {
            " …"
        } else if state.active_id != ProviderId::Osm && state.active_status.ready {
            " LIVE"
        } else {
            ""
        };

        let plain = format!(
            " ● {}{} {} ",
            state.active_id.short_badge(),
            live_tag,
            arrow
        );
        let pill_w = plain.width() as u16;
        let start_col = state.cols.saturating_sub(pill_w).max(1);

        let bg = if state.dropdown_open {
            "\x1B[48;5;25m"
        } else {
            "\x1B[48;5;236m"
        };
        let _ = write!(
            out,
            "\x1B[1;{}H{}\x1B[38;5;255m{} {} {}\x1B[38;5;81m{}\x1B[38;5;255m {} {}",
            start_col,
            bg,
            BOLD,
            dot,
            state.active_id.short_badge(),
            live_tag,
            arrow,
            RESET
        );

        self.hit_targets.push(HitTarget {
            action: HitAction::ToggleDropdown,
            left: start_col,
            right: start_col.saturating_add(pill_w).saturating_sub(1),
            top: 1,
            bottom: 1,
        });
    }

    fn render_provider_dropdown(&mut self, out: &mut String, state: &OverlayState<'_>) {
        let menu_w = state.cols.saturating_sub(2).clamp(28, 38) as usize;
        let inner_w = menu_w - 2;
        let start_col = state.cols.saturating_sub(menu_w as u16).max(1);
        let mut row: u16 = 2;

        let b_bg = "\x1B[48;5;235m";
        let b_fg = "\x1B[38;5;245m";

        let _ = write!(
            out,
            "\x1B[{};{}H{}{}┌{}┐{}",
            row,
            start_col,
            b_bg,
            b_fg,
            "─".repeat(inner_w),
            RESET
        );
        row += 1;

        for (idx, p) in state.providers.iter().enumerate() {
            let selected = idx == state.dropdown_index;
            let row_bg = if selected {
                "\x1B[48;5;25m"
            } else {
                "\x1B[48;5;235m"
            };
            let row_fg = if selected {
                "\x1B[38;5;255m"
            } else {
                "\x1B[38;5;252m"
            };
            let radio = if p.active { "●" } else { "○" };
            let radio_col = if p.active {
                "\x1B[38;5;46m"
            } else {
                "\x1B[38;5;244m"
            };
            let badge = if p.status.ready {
                if p.id == ProviderId::Apple && p.status.mode.contains("macOS") {
                    "MapKit"
                } else {
                    "Live"
                }
            } else {
                "Key?"
            };
            let badge_col = if p.status.ready {
                "\x1B[38;5;81m"
            } else {
                "\x1B[38;5;214m"
            };

            let left_part = format!(" {} {}", radio, p.name);
            let right_part = format!("[{}] ", badge);
            let gap = inner_w
                .saturating_sub(left_part.width() + right_part.width())
                .max(1);

            let _ = write!(
                out,
                "\x1B[{};{}H{}{}│{}{} {} {}{}{}{}{}{}{}{}{}{}│{}",
                row,
                start_col,
                b_bg,
                b_fg,
                row_bg,
                radio_col,
                radio,
                row_fg,
                if selected { BOLD } else { "" },
                p.name,
                RESET,
                row_bg,
                " ".repeat(gap),
                badge_col,
                right_part,
                b_bg,
                b_fg,
                RESET
            );

            self.hit_targets.push(HitTarget {
                action: HitAction::SelectProvider(p.id),
                left: start_col,
                right: start_col.saturating_add(menu_w as u16).saturating_sub(1),
                top: row,
                bottom: row,
            });
            row += 1;
        }

        let _ = write!(
            out,
            "\x1B[{};{}H{}{}├{}┤{}",
            row,
            start_col,
            b_bg,
            b_fg,
            "─".repeat(inner_w),
            RESET
        );
        row += 1;

        let keys_selected = state.dropdown_index == state.providers.len();
        let keys_bg = if keys_selected {
            "\x1B[48;5;25m"
        } else {
            "\x1B[48;5;235m"
        };
        let keys_fg = if keys_selected {
            "\x1B[38;5;255m"
        } else {
            "\x1B[38;5;250m"
        };
        let left_k = " ⚙ Configure API Keys";
        let right_k = "[K] ";
        let k_gap = inner_w
            .saturating_sub(left_k.width() + right_k.width())
            .max(1);

        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│{}{}{}{}{}{}{}{}{}│{}",
            row,
            start_col,
            b_bg,
            b_fg,
            keys_bg,
            keys_fg,
            left_k,
            " ".repeat(k_gap),
            DIM,
            right_k,
            RESET,
            b_bg,
            b_fg,
            RESET
        );

        self.hit_targets.push(HitTarget {
            action: HitAction::OpenSetup,
            left: start_col,
            right: start_col.saturating_add(menu_w as u16).saturating_sub(1),
            top: row,
            bottom: row,
        });
        row += 1;

        let _ = write!(
            out,
            "\x1B[{};{}H{}{}└{}┘{}",
            row,
            start_col,
            b_bg,
            b_fg,
            "─".repeat(inner_w),
            RESET
        );
    }

    fn render_route_banner(&self, out: &mut String, state: &OverlayState<'_>) {
        let Some(route) = state.route else {
            return;
        };
        let max_w = (state.cols as usize).saturating_sub(28).max(24);
        let mode_label = match route.result.mode.as_str() {
            "walking" => "Walk",
            "transit" => "Transit",
            "cycling" => "Bike",
            _ => "Drive",
        };
        let dist_str = format_distance(route.result.distance_meters, state.units);
        let dur_str = route
            .result
            .duration_seconds
            .map(|d| format!(" • {}", format_duration(d)))
            .unwrap_or_default();
        let straight_str = if !route.result.is_straight_line_fallback {
            format!(
                " | Direct {}",
                format_distance(route.result.straight_line_meters, state.units)
            )
        } else {
            " (direct)".to_string()
        };

        let orig = truncate_width(&route.origin_name, 16);
        let dest = truncate_width(&route.destination_name, 16);
        let content = format!(
            " A {} → B {} | {}: {}{}{} | [m] mode [x] clear ",
            orig, dest, mode_label, dist_str, dur_str, straight_str
        );
        let clipped = truncate_width(&content, max_w);
        let _ = write!(
            out,
            "\x1B[1;1H\x1B[48;5;24m\x1B[38;5;255m{}{}{}",
            BOLD, clipped, RESET
        );
    }

    fn render_search_modal(
        &mut self,
        out: &mut String,
        state: &OverlayState<'_>,
        modal: &ModalState,
    ) {
        let ModalState::Search {
            query,
            results,
            selected_index,
            message,
        } = modal
        else {
            return;
        };

        let box_w = (state.cols as usize).saturating_sub(4).min(68).max(24);
        let inner_w = box_w - 2;
        let start_col = ((state.cols as usize).saturating_sub(box_w) / 2 + 1) as u16;
        let extra = if !results.is_empty() {
            results.len() + 1
        } else if !message.is_empty() {
            1
        } else {
            0
        };
        let total_lines = 4 + extra;
        let mut r = (state.rows as usize)
            .saturating_sub(total_lines + 2)
            .max(2) as u16;

        let bg = "\x1B[48;5;235m";
        let border = "\x1B[38;5;81m";

        let title = format!(" Search ({}) ", state.active_id.display_name());
        let top_line = format!(
            "─{}{}",
            title,
            "─".repeat(inner_w.saturating_sub(title.width() + 1))
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}┌{}┐{}",
            r, start_col, bg, border, top_line, RESET
        );
        r += 1;

        let input_max = inner_w.saturating_sub(5);
        let shown: String = if query.chars().count() > input_max {
            query
                .chars()
                .skip(query.chars().count() - input_max)
                .collect()
        } else {
            query.clone()
        };
        let input_line = pad_right(&format!(" ⌕ {}█", shown), inner_w);
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│\x1B[38;5;255m{}{}{}{}{}│{}",
            r, start_col, bg, border, BOLD, input_line, RESET, bg, border, RESET
        );
        r += 1;

        if !message.is_empty() {
            let msg = pad_right(
                &format!(" {}", truncate_width(message, inner_w.saturating_sub(2))),
                inner_w,
            );
            let _ = write!(
                out,
                "\x1B[{};{}H{}{}│\x1B[38;5;222m{}{}│{}",
                r, start_col, bg, border, msg, border, RESET
            );
            r += 1;
        } else if !results.is_empty() {
            let _ = write!(
                out,
                "\x1B[{};{}H{}{}├{}┤{}",
                r,
                start_col,
                bg,
                border,
                "─".repeat(inner_w),
                RESET
            );
            r += 1;
            for (idx, item) in results.iter().enumerate() {
                let is_sel = idx == *selected_index;
                let row_bg = if is_sel { "\x1B[48;5;25m" } else { bg };
                let row_fg = if is_sel {
                    "\x1B[38;5;255m"
                } else {
                    "\x1B[38;5;250m"
                };
                let label = if item.address.is_empty() {
                    format!("{}. {}", idx + 1, item.name)
                } else {
                    format!("{}. {} — {}", idx + 1, item.name, item.address)
                };
                let text = pad_right(
                    &format!(" {}", truncate_width(&label, inner_w.saturating_sub(2))),
                    inner_w,
                );
                let _ = write!(
                    out,
                    "\x1B[{};{}H{}{}│{}{}{}{}{}{}{}│{}",
                    r,
                    start_col,
                    bg,
                    border,
                    row_bg,
                    row_fg,
                    if is_sel { BOLD } else { "" },
                    text,
                    RESET,
                    bg,
                    border,
                    RESET
                );
                self.hit_targets.push(HitTarget {
                    action: HitAction::PickSearchResult(idx),
                    left: start_col,
                    right: start_col.saturating_add(box_w as u16).saturating_sub(1),
                    top: r,
                    bottom: r,
                });
                r += 1;
            }
        }

        let hint = pad_right(
            &format!(
                " {}",
                truncate_width(
                    "Enter: Search / Jump  •  ↑↓: Pick  •  Esc: Close",
                    inner_w.saturating_sub(2)
                )
            ),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│\x1B[38;5;244m{}{}│{}",
            r, start_col, bg, border, hint, border, RESET
        );
        r += 1;
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}└{}┘{}",
            r,
            start_col,
            bg,
            border,
            "─".repeat(inner_w),
            RESET
        );
    }

    fn render_directions_modal(
        &self,
        out: &mut String,
        state: &OverlayState<'_>,
        modal: &ModalState,
    ) {
        let ModalState::Directions {
            field,
            origin_text,
            dest_text,
            mode,
            message,
        } = modal
        else {
            return;
        };

        let box_w = (state.cols as usize).saturating_sub(4).min(72).max(28);
        let inner_w = box_w - 2;
        let start_col = ((state.cols as usize).saturating_sub(box_w) / 2 + 1) as u16;
        let mut r = state.rows.saturating_sub(9).max(2);

        let bg = "\x1B[48;5;235m";
        let border = "\x1B[38;5;39m";

        let title = format!(
            " Distance & Directions ({}) ",
            state.active_id.display_name()
        );
        let top_line = format!(
            "─{}{}",
            title,
            "─".repeat(inner_w.saturating_sub(title.width() + 1))
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}┌{}┐{}",
            r, start_col, bg, border, top_line, RESET
        );
        r += 1;

        let orig_active = *field == 0;
        let orig_disp = if !origin_text.is_empty() {
            format!("{}{}", origin_text, if orig_active { "█" } else { "" })
        } else if orig_active {
            "█ (Enter for current center)".to_string()
        } else {
            "(Current map center)".to_string()
        };
        let orig_row = pad_right(
            &format!(
                " From [A]: {}",
                truncate_width(&orig_disp, inner_w.saturating_sub(12))
            ),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│{}{}{}{}{}│{}",
            r,
            start_col,
            bg,
            border,
            if orig_active {
                "\x1B[48;5;24m\x1B[38;5;255m\x1B[1m"
            } else {
                "\x1B[38;5;250m"
            },
            orig_row,
            RESET,
            bg,
            border,
            RESET
        );
        r += 1;

        let dest_active = *field == 1;
        let dest_disp = if !dest_text.is_empty() {
            format!("{}{}", dest_text, if dest_active { "█" } else { "" })
        } else if dest_active {
            "█ (e.g. JFK Airport, Eiffel Tower)".to_string()
        } else {
            "(Destination)".to_string()
        };
        let dest_row = pad_right(
            &format!(
                " To   [B]: {}",
                truncate_width(&dest_disp, inner_w.saturating_sub(12))
            ),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│{}{}{}{}{}│{}",
            r,
            start_col,
            bg,
            border,
            if dest_active {
                "\x1B[48;5;24m\x1B[38;5;255m\x1B[1m"
            } else {
                "\x1B[38;5;250m"
            },
            dest_row,
            RESET,
            bg,
            border,
            RESET
        );
        r += 1;

        let modes = [
            ("driving", "Driving"),
            ("walking", "Walking"),
            ("transit", "Transit"),
            ("cycling", "Cycling"),
        ];
        let pills = modes
            .iter()
            .map(|(k, lbl)| {
                if mode == k {
                    format!("[● {}]", lbl)
                } else {
                    format!("  {} ", lbl)
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mode_row = pad_right(
            &format!(" Mode: {}", truncate_width(&pills, inner_w.saturating_sub(8))),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│\x1B[38;5;81m{}{}│{}",
            r, start_col, bg, border, mode_row, border, RESET
        );
        r += 1;

        if !message.is_empty() {
            let msg = pad_right(
                &format!(" {}", truncate_width(message, inner_w.saturating_sub(2))),
                inner_w,
            );
            let _ = write!(
                out,
                "\x1B[{};{}H{}{}│\x1B[38;5;222m{}{}│{}",
                r, start_col, bg, border, msg, border, RESET
            );
            r += 1;
        }

        let hint = pad_right(
            &format!(
                " {}",
                truncate_width(
                    "Enter: Next / Route  •  ↑↓: Field  •  Tab: Mode  •  Esc: Close",
                    inner_w.saturating_sub(2)
                )
            ),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│\x1B[38;5;244m{}{}│{}",
            r, start_col, bg, border, hint, border, RESET
        );
        r += 1;
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}└{}┘{}",
            r,
            start_col,
            bg,
            border,
            "─".repeat(inner_w),
            RESET
        );
    }

    fn render_help_modal(&self, out: &mut String, state: &OverlayState<'_>) {
        let lines = [
            "Navigation (Classic MapSCII)",
            "  Arrows / h j k l / Drag    Pan the map",
            "  a / z  or  + / - / Scroll  Zoom in / out",
            "  Click                      Center map at cursor",
            "  c                          Toggle Braille / ASCII mode",
            "  t                          Toggle Dark / Bright theme",
            "",
            "MapSCII Live Features",
            "  p / Tab / Click top-right  Provider dropdown (Google / Apple / OSM)",
            "  /                          Search places live & jump",
            "  d                          Distance & route directions (A → B)",
            "  m                          Cycle travel mode (drive/walk/transit/bike)",
            "  u                          Toggle distance units (mi+km / mi / km)",
            "  x                          Clear active route / pin",
            "  K (Shift+K)                Configure your own API keys",
            "  ?                          Toggle this help",
            "  q / Ctrl+C                 Quit",
        ];

        let box_w = (state.cols as usize).saturating_sub(4).min(76).max(32);
        let inner_w = box_w - 2;
        let start_col = ((state.cols as usize).saturating_sub(box_w) / 2 + 1) as u16;
        let mut r = ((state.rows as usize).saturating_sub(lines.len() + 3) / 2).max(2) as u16;

        let bg = "\x1B[48;5;235m";
        let border = "\x1B[38;5;81m";
        let title = " MapSCII Live — Controls ";
        let top_line = format!(
            "─{}{}",
            title,
            "─".repeat(inner_w.saturating_sub(title.width() + 1))
        );
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}┌{}┐{}",
            r, start_col, bg, border, top_line, RESET
        );
        r += 1;

        for line in &lines {
            let heading = !line.is_empty() && !line.starts_with("  ");
            let color = if heading {
                "\x1B[38;5;226m\x1B[1m"
            } else {
                "\x1B[38;5;252m"
            };
            let padded = pad_right(
                &format!(" {}", truncate_width(line, inner_w.saturating_sub(2))),
                inner_w,
            );
            let _ = write!(
                out,
                "\x1B[{};{}H{}{}│{}{}{}{}{}│{}",
                r, start_col, bg, border, color, padded, RESET, bg, border, RESET
            );
            r += 1;
        }

        let foot = pad_right(" Press any key or Esc to close", inner_w);
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}│\x1B[38;5;244m{}{}│{}",
            r, start_col, bg, border, foot, border, RESET
        );
        r += 1;
        let _ = write!(
            out,
            "\x1B[{};{}H{}{}└{}┘{}",
            r,
            start_col,
            bg,
            border,
            "─".repeat(inner_w),
            RESET
        );
    }
}

fn pad_right(s: &str, width: usize) -> String {
    let w = s.width();
    if w >= width {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(width - w))
    }
}

fn truncate_width(s: &str, max_w: usize) -> String {
    if s.width() <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(1);
        if w + cw + 1 > max_w {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::ProviderManager;
    use crate::user_config::UserConfig;

    #[test]
    fn test_dropdown_hit_testing() {
        let cfg = UserConfig::default();
        let pm = ProviderManager::new(&cfg);
        let providers = pm.list();
        let status = pm.active_status();
        let mut overlay = Overlay::new();
        let out = overlay.render(&OverlayState {
            cols: 100,
            rows: 30,
            active_id: pm.active_id,
            active_status: &status,
            providers: &providers,
            dropdown_open: true,
            dropdown_index: 0,
            live_loading: false,
            modal: None,
            route: None,
            units: "auto",
        });

        assert!(out.contains("Google Maps"));
        assert!(out.contains("Apple Maps"));
        assert!(out.contains("OpenStreetMap"));
        assert!(matches!(overlay.hit_test(95, 1), Some(HitAction::ToggleDropdown)));
        assert!(matches!(
            overlay.hit_test(85, 3),
            Some(HitAction::SelectProvider(ProviderId::Google))
        ));
        assert!(matches!(
            overlay.hit_test(85, 4),
            Some(HitAction::SelectProvider(ProviderId::Apple))
        ));
        assert!(matches!(overlay.hit_test(85, 7), Some(HitAction::OpenSetup)));
    }
}
