use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex, ActiveTheme, Icon, Sizable,
};
use gpui_kit::component::{select::SelectDelegate, IndexPath};

pub(super) enum PresetEdit {
    Create,
    Rename(u64),
}

#[derive(Clone)]
pub(super) struct ModeChoice {
    value: (Mode, Option<u64>),
    title: SharedString,
    owner: WeakEntity<Settings>,
}

impl ModeChoice {
    pub(super) fn selection(settings: &AppSettings) -> (Mode, Option<u64>) {
        (settings.mode, settings.selected_preset)
    }

    pub(super) fn items(settings: &AppSettings, cx: &Context<Settings>) -> ModeList {
        let builtins = MODES
            .into_iter()
            .filter(|(mode, _, _)| *mode != Mode::Off)
            .map(|(mode, _, name)| Self {
                value: (mode, None),
                title: name.into(),
                owner: cx.weak_entity(),
            });
        ModeList(
            builtins
                .chain(settings.presets.iter().map(|p| Self {
                    value: (p.mode, Some(p.id)),
                    title: p.name.clone().into(),
                    owner: cx.weak_entity(),
                }))
                .collect(),
        )
    }
}

impl SelectItem for ModeChoice {
    type Value = (Mode, Option<u64>);

    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(
            h_flex()
                .w(rems(46.))
                .max_w_full()
                .child(HoverLabel(self.title.clone()))
                .into_any_element(),
        )
    }
}

// GPUI Kit's default Select rows put the check on the right, next to Delete.
pub(super) struct ModeList(Vec<ModeChoice>);

impl SelectDelegate for ModeList {
    type Item = ModeChoice;

    fn items_count(&self, _: usize) -> usize {
        self.0.len()
    }

    fn item(&self, ix: IndexPath) -> Option<&Self::Item> {
        self.0.get(ix.row)
    }

    fn position<V: PartialEq>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SelectItem<Value = V>,
    {
        self.0.position(value)
    }

    fn render_item(
        &self,
        _: IndexPath,
        item: &ModeChoice,
        checked: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let delete = item.owner.clone();
        let mut row = h_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .size_4()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(checked.then(|| {
                        div()
                            .id("mode-check")
                            .flex()
                            .child(Icon::new(IconName::Check).xsmall())
                            .test_support()
                    })),
            )
            .child(HoverLabel(item.title.clone()));
        if let Some(id) = item.value.1 {
            let button = Button::new(("delete-preset", id as usize))
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::X).text_color(cx.theme().danger))
                .accessibility_label(format!("删除预设 {}", item.title))
                .tooltip("删除预设")
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = delete.update(cx, |this, cx| {
                        let mut presets = this.snapshot.settings.presets.clone();
                        presets.retain(|p| p.id != id);
                        if this.busy {
                            return;
                        }
                        this.run(Operation::Presets(presets), false, window, cx);
                    });
                });
            // Select still reserves a clipped trailing check slot. Use it for Delete
            // while retaining the list viewport's vertical clip during scrolling.
            row = row.child(
                canvas(
                    move |bounds, window, cx| {
                        let mut action = button.into_any_element();
                        action.layout_as_root(AvailableSpace::min_size(), window, cx);
                        let shift = window.rem_size() * 1.25;
                        let mut mask = window.content_mask();
                        mask.bounds.size.width += shift;
                        window.defer_draw(
                            action,
                            bounds.origin + point(shift, px(0.)),
                            gpui_kit::base::POPUP_PRIORITY + 1,
                            Some(mask),
                        );
                    },
                    |_, _, _, _| {},
                )
                .size_5()
                .flex_shrink_0(),
            );
        }
        Some(row.into_any_element())
    }
}

fn default_name(presets: &[Preset]) -> String {
    (1..)
        .map(|i| format!("自定义 {i}"))
        .find(|name| !presets.iter().any(|p| p.name == *name))
        .unwrap()
}

impl Settings {
    pub(super) fn mode_picker(
        settings: &AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SelectState<ModeList>>, Subscription) {
        let items = ModeChoice::items(settings, cx);
        let index = items.position(&ModeChoice::selection(settings));
        let mode = cx.new(|cx| SelectState::new(items, index, window, cx).searchable(false));
        let subscription = cx.subscribe_in(&mode, window, |this, _, event, window, cx| {
            if let SelectEvent::Confirm(Some((mode, preset))) = event {
                // Switch from the current draft, including any unsaved style edits.
                let mut draft = this.draft();
                // Drop an abandoned edit only if no other screen still uses it.
                if let Some(id) = draft.selected_preset.filter(|id| {
                    Some(*id) != *preset
                        && !draft
                            .other_screens
                            .iter()
                            .any(|s| s.selected_preset == Some(*id))
                }) {
                    this.edits.preset_profiles.remove(&id);
                }
                this.preset_saved = None;
                draft.select_mode(*mode, *preset);
                this.edits.screen.mode = Some(draft.mode);
                this.edits.screen.selected_preset = draft.selected_preset;
                this.edits.screen.builtin_appearance = draft.builtin_appearance;
                for n in &mut this.numbers {
                    n.pending = false;
                }
                this.sync(window, cx);
            }
        });
        (mode, subscription)
    }

    pub(super) fn update_preset(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.draft().selected_preset != Some(id)
            || !self.validate_numbers(window, cx)
        {
            return;
        }
        let Some(profile) = self.edits.preset_profiles.get(&id) else {
            return;
        };
        let mut presets = self.snapshot.settings.presets.clone();
        let Some(preset) = presets.iter_mut().find(|p| p.id == id) else {
            return;
        };
        preset.profile.clone_from(profile);
        self.run(Operation::Presets(presets), false, window, cx);
    }

    pub(super) fn confirm_preset_save(&mut self, id: u64, cx: &mut Context<Self>) {
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                this.preset_saved = None;
                cx.notify();
            });
        });
        self.preset_saved = Some((id, expire));
    }

    pub(super) fn edit_preset(
        &mut self,
        edit: PresetEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let presets = &self.snapshot.settings.presets;
        let name = match edit {
            PresetEdit::Create => String::new(),
            PresetEdit::Rename(id) => {
                let Some(p) = presets.iter().find(|p| p.id == id) else {
                    return;
                };
                p.name.clone()
            }
        };
        let placeholder = default_name(presets);
        self.preset_edit = Some(edit);
        self.preset_name.update(cx, |state, cx| {
            state.set_placeholder(placeholder, window, cx);
            state.set_value(name, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        self.changed(cx);
    }

    pub(super) fn save_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let rename = match self.preset_edit {
            None => return,
            Some(PresetEdit::Create) => None,
            Some(PresetEdit::Rename(id)) => Some(id),
        };
        let mut presets = self.snapshot.settings.presets.clone();
        let mut name = self.preset_name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            name = default_name(&presets);
        }
        if MODES.iter().any(|(_, _, label)| *label == name)
            || presets
                .iter()
                .any(|p| Some(p.id) != rename && p.name.eq_ignore_ascii_case(&name))
        {
            self.error = Some("预设名称已存在，请换一个名称".into());
            cx.notify();
            return;
        }
        if let Some(id) = rename {
            let Some(p) = presets.iter_mut().find(|p| p.id == id) else {
                return;
            };
            if p.name == name {
                self.preset_edit = None;
                self.changed(cx);
                return;
            }
            p.name = name;
        } else {
            if !self.validate_numbers(window, cx) {
                return;
            }
            let draft = self.draft();
            let id = (1..)
                .find(|id| !presets.iter().any(|p| p.id == *id))
                .unwrap();
            presets.push(Preset {
                id,
                name,
                mode: draft.mode,
                profile: Self::profile(&draft),
            });
        }
        self.run(Operation::Presets(presets), false, window, cx);
    }
}
