use mosaic_core::theme::SPACE_SM;
use nsh_core::prelude::*;

use super::{SettingsDraftState, SettingsSurfaceAction, post_settings_action};
use crate::ui::{UiTextRole, ui_card, ui_disclosure, ui_list_option, ui_text, ui_text_input};

pub(super) const SYSTEM_FONT: &str = "系统默认";

#[derive(PartialEq)]
struct Family {
    name: SharedString,
    folded: String,
}

/// The inventory outlives a category mount. Only the open picker owns a query.
#[derive(Clone, Copy)]
pub(super) struct FontPicker {
    trigger: ElementRef,
    open: Signal<bool>,
    requested_for: Stored<Option<u64>>,
    families: Signal<Option<Vec<Family>>>,
}

impl FontPicker {
    pub(super) fn new() -> Self {
        Self {
            trigger: element_ref(),
            open: signal(false),
            requested_for: stored(None),
            families: signal(None),
        }
    }

    pub(super) fn receive(self, names: Vec<String>) {
        let families = names
            .into_iter()
            .map(|name| Family {
                folded: name.to_lowercase(),
                name: name.into(),
            })
            .collect();
        self.families.set(Some(families));
    }

    pub(super) fn close(self) {
        self.open.set(false);
    }

    pub(super) fn dismiss(self) -> bool {
        if !self.open.get_untracked() {
            return false;
        }
        self.close();
        self.trigger.focus();
        true
    }

    pub(super) fn button(self, draft: Signal<SettingsDraftState>) -> impl IntoElement {
        ui_disclosure("界面字体", self.trigger, self.open, move || {
            if self.dismiss() {
                return;
            }
            self.open.set(true);
            let id = draft.with_untracked(|s| s.committed.session_id);
            if self.families.with_untracked(Option::is_none)
                && self.requested_for.replace(Some(id)) != Some(id)
            {
                post_settings_action(draft, SettingsSurfaceAction::RequestFontFamilies);
            }
        })
    }

    pub(super) fn panel(
        self,
        draft: Signal<SettingsDraftState>,
        composing: Signal<bool>,
    ) -> impl IntoElement {
        when(
            move || self.open.get(),
            move || self.search(draft, composing),
        )
    }

    // Only indices are filtered. Original spellings and folded search keys
    // stay in the inventory, including when a row is recycled during a scroll.
    fn matching(self, query: Signal<String>) -> Memo<Vec<Option<usize>>> {
        computed(move || {
            let needle = query.with(|s| s.trim().to_lowercase());
            let mut rows = Vec::new();
            // None is the system choice, never a reserved installed-family name.
            if SYSTEM_FONT.contains(&needle) {
                rows.push(None);
            }
            self.families.with(|families| {
                if let Some(families) = families {
                    rows.extend(families.iter().enumerate().filter_map(|(index, family)| {
                        family.folded.contains(&needle).then_some(Some(index))
                    }));
                }
            });
            rows
        })
    }

    fn search(self, draft: Signal<SettingsDraftState>, composing: Signal<bool>) -> View {
        let query = signal(String::new());
        let focused = signal(false);
        let panel = element_ref();
        let results = element_ref();
        let active = signal(None::<usize>);
        let mounted = signal(None::<(usize, ElementRef)>);
        cleanup(move || composing.set(false));

        let matches = self.matching(query);
        let family_at = move |row: usize| {
            let index = matches.with(|rows| rows.get(row).copied().flatten())?;
            self.families.with(|families| {
                families
                    .as_ref()?
                    .get(index)
                    .map(|family| family.name.clone())
            })
        };
        let choose = move |row: usize| {
            if matches.with_untracked(|rows| row < rows.len()) && self.dismiss() {
                let family = family_at(row).map(|name| name.to_string());
                draft.update(|s| s.committed.ui_font_family.clone_from(&family));
                post_settings_action(draft, SettingsSurfaceAction::SetFontFamily { family });
            }
        };
        let status = computed(move || {
            self.families.with(|families| match families {
                None => "正在读取本机字体…",
                Some(names) if names.is_empty() => "未找到可用的本机字体，可使用系统默认。",
                Some(_) if matches.with(Vec::is_empty) => "没有匹配的字体，请更换关键词。",
                Some(_) => "",
            })
        });
        // Keep text input active (including IME) while navigating virtual rows.
        // Bind only during actual search focus so the rail keeps its own arrows.
        let visible = stored(None::<(usize, usize)>);
        effect(move || {
            if !focused.get() || composing.get() {
                return;
            }
            for key in ["down", "up", "pagedown", "pageup"] {
                on_key_with(
                    key,
                    KeyOptions {
                        when: nsh_core::keymap::When::Always,
                        repeat: true,
                        ..Default::default()
                    },
                    move |_| {
                        let Some(last) = matches.with_untracked(Vec::len).checked_sub(1) else {
                            return;
                        };
                        let range = visible.get();
                        let page = range.map_or(1, |(a, b)| b - a + 1);
                        let next = match (key, active.get_untracked()) {
                            ("up" | "pageup", None) | ("up", Some(0)) => last,
                            (_, None) => 0,
                            ("up", Some(row)) => row - 1,
                            ("down", Some(row)) => (row + 1) % (last + 1),
                            ("pageup", Some(row)) => row.saturating_sub(page),
                            (_, Some(row)) => (row + page).min(last),
                        };
                        active.set(Some(next));
                        if screen_reader() && !reads_active_descendants() {
                            let name = family_at(next).unwrap_or_else(|| SYSTEM_FONT.into());
                            announce_for_accessibility(name.to_string());
                        }
                        if !range.is_some_and(|(a, b)| (a..=b).contains(&next)) {
                            let bottom = range.is_some_and(|(_, b)| next > b);
                            results.scroll_to_index(
                                next as u32,
                                Percentage(if bottom { 1.0 } else { 0.0 }),
                                px(0.0),
                                false,
                            );
                        }
                    },
                );
            }
        });
        let input = ui_text_input(
            move || query.get(),
            "搜索本机字体".to_owned(),
            false,
            move |text| {
                active.set(None);
                mounted.set(None);
                query.set(text.to_owned());
                results.scroll_to_offset(px(0.0), false);
            },
            move |_| {
                if focused.get_untracked() && !composing.get_untracked() {
                    choose(active.get_untracked().unwrap_or(0));
                }
            },
        )
        .auto_focus(true)
        .auto_correct(false)
        .submit_behavior(SubmitBehavior::Submit)
        .role(AccessibilityRole::Combobox)
        .accessibility_controls(move || matches.with(|rows| (!rows.is_empty()).then_some(results)))
        .accessibility_active_descendant(move || {
            let current = active.get()?;
            mounted
                .get()
                .filter(|(i, _)| *i == current && focused.get())
                .map(|(_, row)| row)
        })
        .accessibility_state(|| AccessibilityState {
            expanded: Some(true),
            ..Default::default()
        })
        .on_focus(move || {
            focused.set(true);
            panel.reveal(
                RevealOptions::default()
                    .vertical(ScrollAlignment::Nearest)
                    .animated(false),
            );
        })
        .on_blur(move || {
            focused.set(false);
            composing.set(false);
        })
        .on_composition_change(move |ime: &Composition| composing.set(ime.composing))
        .label(SharedString::from("搜索本机字体"))
        .w_full();

        let rows = move || {
            list(
                move || matches.with(Vec::len),
                move |at| {
                    let target = element_ref();
                    let family = computed(move || family_at(at.index()));
                    let title =
                        computed(move || family.get().unwrap_or_else(|| SYSTEM_FONT.into()));
                    let selected = computed(move || {
                        draft.with(|s| {
                            s.committed.ui_font_family.as_deref() == family.get().as_deref()
                        })
                    });
                    let highlighted =
                        computed(move || focused.get() && active.get() == Some(at.index()));
                    // As in NSH's Listbox, a recycled row owns this binding only while
                    // highlighted. Registration must not subscribe the row to itself.
                    effect(move || {
                        let index = highlighted.get().then(|| at.index());
                        untracked(|| {
                            if let Some(index) = index {
                                mounted.set(Some((index, target)));
                            } else if mounted.get().is_some_and(|(_, row)| row == target) {
                                mounted.set(None);
                            }
                        });
                    });
                    ui_list_option(title, selected, highlighted, move || choose(at.index()))
                        .element_ref(&target)
                },
            )
            .key_at(move |row| matches.with(|rows| rows[row]))
            .element_ref(&results)
            .role(AccessibilityRole::Listbox)
            .label(SharedString::from("字体列表"))
            .viewability(Viewability {
                item_visible_threshold: Some(Percentage(1.0)),
                ..Default::default()
            })
            .on_viewable_items_change(move |items: &ViewableItems| {
                visible.replace(items.viewable);
            })
            .estimated_item_size(px(36.0))
            .w_full()
            .h(px(144.0))
        };

        ui_card()
            .element_ref(&panel)
            .w_full()
            .p(px(SPACE_SM))
            .gap(px(SPACE_SM))
            .child(input)
            .child(when(
                move || !status.get().is_empty(),
                move || {
                    ui_text(move || SharedString::from(status.get()), UiTextRole::Meta)
                        .role(AccessibilityRole::Status)
                        .label(move || SharedString::from(status.get()))
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                        .w_full()
                },
            ))
            .child(when(move || !matches.with(Vec::is_empty), rows))
    }
}
