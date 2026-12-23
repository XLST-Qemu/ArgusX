//! Modal editors for Governor rules (with 3-way Priority Boost, custom Ideal
//! Processor, saved Mask Preset chips, and `ThreadRule` list editor), Mask
//! Presets, and Game Mode Launch Actions.

use super::{
    MEMORY_PRIORITIES, PRIORITIES, SETTABLE_IO_PRIORITIES, THREAD_PRIORITIES, next_uid, parse_mask,
    read_cpu_sets,
};
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::widgets::{Field, Tone};
use crate::frontend::*;
use argus_core::rules::LaunchAction;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;

fn ids(value: &Value) -> Vec<u32> {
    values(value)
        .iter()
        .filter_map(|v| v.as_u64().and_then(|id| u32::try_from(id).ok()))
        .collect()
}

fn group0_mask(topology: &Value, wanted: &[u32]) -> Option<u64> {
    let group = values(&topology["groups"]).first()?;
    let set: HashSet<u32> = wanted.iter().copied().collect();
    let mask = ids(&group["cpuSets"])
        .into_iter()
        .take(64)
        .enumerate()
        .filter(|(_, id)| set.contains(id))
        .fold(0u64, |acc, (bit, _)| acc | (1u64 << bit));
    (mask != 0).then_some(mask)
}

fn cleanup_forms_with_prefix(forms: &mut HashMap<String, Entity<InputState>>, prefix: &str) {
    forms.retain(|k, _| !k.starts_with(prefix));
}

impl Desktop {
    /// Opens the rule editor modal with a draft cloned from `rule`.
    pub(in crate::frontend) fn open_governor_rule(
        &mut self,
        rule: Value,
        game_mode: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data.contains_key("cpuTopology") {
            self.request(
                AppCommand::CpuTopology,
                Some("cpuTopology"),
                RequestMeta::default(),
                window,
                cx,
            );
        }
        cleanup_forms_with_prefix(&mut self.overlay.forms, "gr-tr-");
        let mut draft = rule;
        // Attach stable UI IDs to existing thread sub-rules so their form inputs survive add/delete.
        let threads_with_ids: Vec<Value> = values(&draft["threads"])
            .iter()
            .map(|tr| {
                let mut tr = tr.clone();
                if tr["uid"].as_str().is_none() {
                    tr["uid"] = json!(next_uid("tr"));
                }
                tr
            })
            .collect();
        draft["threads"] = Value::Array(threads_with_ids);

        self.form("gr-name", text(&draft, "name"), window, cx);
        self.form("gr-service", text(&draft, "service"), window, cx);
        let affinity_str = draft["affinity"]
            .as_u64()
            .filter(|&m| m != 0)
            .map(|m| format!("0x{m:X}"))
            .unwrap_or_default();
        self.form("gr-affinity", &affinity_str, window, cx);
        let cpu_sets_str = ids(&draft["cpuSets"])
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        self.form("gr-cpuSets", &cpu_sets_str, window, cx);
        let ideal_custom_str = if draft["ideal"]["kind"].as_str() == Some("custom") {
            draft["ideal"]["cpu"]
                .as_u64()
                .map(|c| c.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.form("gr-ideal-custom", &ideal_custom_str, window, cx);
        let job_cpu_str = draft["cpuCap"]
            .as_f64()
            .map(|p| format!("{p:.1}"))
            .unwrap_or_default();
        self.form("gr-job-cpu", &job_cpu_str, window, cx);
        let job_mem_str = draft["memoryCapMb"]
            .as_u64()
            .map(|m| m.to_string())
            .unwrap_or_default();
        self.form("gr-job-mem", &job_mem_str, window, cx);
        let when_cpu_str = draft["when"]["cpuAbove"]
            .as_f64()
            .map(|c| format!("{c:.1}"))
            .unwrap_or_default();
        self.form("gr-when-cpu", &when_cpu_str, window, cx);
        let when_mem_str = draft["when"]["memoryAboveMb"]
            .as_u64()
            .map(|m| m.to_string())
            .unwrap_or_default();
        self.form("gr-when-mem", &when_mem_str, window, cx);
        let when_secs_str = draft["when"]["forSecs"]
            .as_u64()
            .filter(|&s| s > 0)
            .map(|s| s.to_string())
            .unwrap_or_default();
        self.form("gr-when-secs", &when_secs_str, window, cx);
        self.form(
            "gr-launch-program",
            text(&draft["launch"], "program"),
            window,
            cx,
        );
        self.form(
            "gr-launch-args",
            text(&draft["launch"], "arguments"),
            window,
            cx,
        );
        self.form(
            "gr-launch-command",
            text(&draft["launch"], "command"),
            window,
            cx,
        );

        let args = json!({
            "gameMode": game_mode,
            "draft": draft,
        });
        self.open_dialog("governorRule", args, window, cx);
    }

    /// Initializes modal form inputs after `open_dialog` clears prior modal forms.
    pub(in crate::frontend) fn init_governor_dialog(
        &mut self,
        kind: dialogs::ModalKind,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data.contains_key("cpuTopology") {
            self.request(
                AppCommand::CpuTopology,
                Some("cpuTopology"),
                RequestMeta::default(),
                window,
                cx,
            );
        }
        match kind {
            dialogs::ModalKind::GovernorRule => {
                let draft = &args["draft"];
                self.form("gr-name", text(draft, "name"), window, cx);
                self.form("gr-service", text(draft, "service"), window, cx);
                let affinity_str = draft["affinity"]
                    .as_u64()
                    .filter(|&m| m != 0)
                    .map(|m| format!("0x{m:X}"))
                    .unwrap_or_default();
                self.form("gr-affinity", &affinity_str, window, cx);
                let cpu_sets_str = ids(&draft["cpuSets"])
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                self.form("gr-cpuSets", &cpu_sets_str, window, cx);
                let ideal_custom_str = if draft["ideal"]["kind"].as_str() == Some("custom") {
                    draft["ideal"]["cpu"]
                        .as_u64()
                        .map(|c| c.to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                self.form("gr-ideal-custom", &ideal_custom_str, window, cx);
                let job_cpu_str = draft["cpuCap"]
                    .as_f64()
                    .map(|p| format!("{p:.1}"))
                    .unwrap_or_default();
                self.form("gr-job-cpu", &job_cpu_str, window, cx);
                let job_mem_str = draft["memoryCapMb"]
                    .as_u64()
                    .map(|m| m.to_string())
                    .unwrap_or_default();
                self.form("gr-job-mem", &job_mem_str, window, cx);
                let when_cpu_str = draft["when"]["cpuAbove"]
                    .as_f64()
                    .map(|c| format!("{c:.1}"))
                    .unwrap_or_default();
                self.form("gr-when-cpu", &when_cpu_str, window, cx);
                let when_mem_str = draft["when"]["memoryAboveMb"]
                    .as_u64()
                    .map(|m| m.to_string())
                    .unwrap_or_default();
                self.form("gr-when-mem", &when_mem_str, window, cx);
                let when_secs_str = draft["when"]["forSecs"]
                    .as_u64()
                    .filter(|&s| s > 0)
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                self.form("gr-when-secs", &when_secs_str, window, cx);
                self.form(
                    "gr-launch-program",
                    text(&draft["launch"], "program"),
                    window,
                    cx,
                );
                self.form(
                    "gr-launch-args",
                    text(&draft["launch"], "arguments"),
                    window,
                    cx,
                );
                self.form(
                    "gr-launch-command",
                    text(&draft["launch"], "command"),
                    window,
                    cx,
                );
            }
            dialogs::ModalKind::GovernorMask => {
                self.form("gmask-name", text(&args["draft"], "name"), window, cx);
            }
            dialogs::ModalKind::GovernorGamemode => {}
            _ => {}
        }
    }

    /// Opens the mask preset editor for `index` (existing or new).
    pub(in crate::frontend) fn open_governor_mask(
        &mut self,
        index: usize,
        mask: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data.contains_key("cpuTopology") {
            self.request(
                AppCommand::CpuTopology,
                Some("cpuTopology"),
                RequestMeta::default(),
                window,
                cx,
            );
        }
        self.form("gmask-name", text(&mask, "name"), window, cx);
        let args = json!({"draft": mask, "index": index});
        self.open_dialog("governorMask", args, window, cx);
    }

    /// Opens the isolation-zone core picker for rules with a foreground or
    /// background core rule.
    pub(in crate::frontend) fn open_governor_core_isolation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data.contains_key("cpuTopology") {
            self.request(
                AppCommand::CpuTopology,
                Some("cpuTopology"),
                RequestMeta::default(),
                window,
                cx,
            );
        }
        let active = number(&self.data["governor"], "activeProfile").max(0.) as usize;
        let mask = self.data["governor"]["profiles"][active]["coreIsolationMask"]
            .as_u64()
            .unwrap_or(0);
        let args = json!({
            "draft": {"mask": mask, "cpuSets": []},
            "index": 0,
            "role": "coreIsolation",
        });
        self.open_dialog("governorMask", args, window, cx);
    }

    /// Opens the Game Mode launch actions editor.
    pub(in crate::frontend) fn open_governor_gamemode(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cleanup_forms_with_prefix(&mut self.overlay.forms, "gm-en-");
        cleanup_forms_with_prefix(&mut self.overlay.forms, "gm-dis-");
        let governor = &self.data["governor"];
        let with_ids = |list: &Value| -> Value {
            Value::Array(
                values(list)
                    .iter()
                    .map(|a| {
                        let mut a = a.clone();
                        a["id"] = json!(next_uid("gm"));
                        a
                    })
                    .collect(),
            )
        };
        let args = json!({
            "draft": {
                "onEnable": with_ids(&governor["gamemode"]["onEnable"]),
                "onDisable": with_ids(&governor["gamemode"]["onDisable"]),
            }
        });
        self.open_dialog("governorGamemode", args, window, cx);
    }

    fn governor_tf(
        &mut self,
        key: &str,
        placeholder_key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.overlay.forms.contains_key(key) {
            self.form(key, "", window, cx);
        }
        let input = self.overlay.forms.get(key).unwrap().clone();
        self.text_field(
            &input,
            Input::new(&input),
            Field::Boxed,
            SharedString::from(label(placeholder_key)),
            true,
            window,
            cx,
        )
    }

    fn field_row(&self, caption: String, control: AnyElement) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .w(px(148.))
                    .flex_shrink_0()
                    .text_size(theme::font(13.))
                    .child(caption),
            )
            .child(div().flex_1().min_w_0().child(control))
            .into_any_element()
    }

    fn field_row_block(&self, caption: String, lines: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(
                div()
                    .w(px(148.))
                    .pt(px(6.))
                    .flex_shrink_0()
                    .text_size(theme::font(13.))
                    .child(caption),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(lines),
            )
            .into_any_element()
    }

    fn governor_clusters(&self) -> Vec<(u64, Vec<u32>)> {
        values(&self.data["cpuTopology"]["clusters"])
            .iter()
            .enumerate()
            .filter_map(|(position, cluster)| {
                let cpus = ids(&cluster["cpuSets"]);
                (!cpus.is_empty())
                    .then(|| (cluster["index"].as_u64().unwrap_or(position as u64), cpus))
            })
            .collect()
    }

    /// Renders the full rule editor modal.
    pub(in crate::frontend) fn governor_rule_dialog(
        &mut self,
        dialog: Dialog,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let id = modal.id;
        let draft = modal.args["draft"].clone();
        let enabled = boolean(&draft, "enabled");
        let priority = draft["priority"].as_str().unwrap_or("");
        let priority_index = PRIORITIES.iter().position(|p| *p == priority);
        let efficiency = draft["efficiency"].clone();
        let io = draft["ioPriority"].as_str().unwrap_or("");
        let io_index = SETTABLE_IO_PRIORITIES.iter().position(|p| *p == io);
        let mem = draft["memoryPriority"].as_str().unwrap_or("");
        let mem_index = MEMORY_PRIORITIES.iter().position(|p| *p == mem);
        let boost = draft["priorityBoost"].as_bool();
        let ideal_kind = draft["ideal"]["kind"].as_str().unwrap_or("");
        let scheduling_class = draft["schedulingClass"]
            .as_u64()
            .filter(|class| *class <= 9)
            .map(|class| class as u8);
        let scheduling_index = scheduling_class
            .and_then(|class| {
                crate::frontend::scheduling_dialogs::TIME_SLICES
                    .iter()
                    .position(|(value, _)| *value == class)
            })
            .map_or(0, |index| index + 1);
        let core_rule = draft["coreRule"].as_str().unwrap_or("");
        let core_rule_index = match core_rule {
            "foreground" => 1,
            "background" => 2,
            _ => 0,
        };

        let name_field = self.governor_tf("gr-name", "governor.rules.namePlaceholder", window, cx);
        let service_field = self.governor_tf(
            "gr-service",
            "governor.rules.servicePlaceholder",
            window,
            cx,
        );
        let affinity_field = self.governor_tf(
            "gr-affinity",
            "governor.rules.affinityPlaceholder",
            window,
            cx,
        );
        let cpu_sets_field = self.governor_tf(
            "gr-cpuSets",
            "governor.rules.cpuSetsPlaceholder",
            window,
            cx,
        );
        let ideal_custom_field = self.governor_tf(
            "gr-ideal-custom",
            "governor.rules.idealCustomPlaceholder",
            window,
            cx,
        );
        let job_cpu_field = self.governor_tf(
            "gr-job-cpu",
            "governor.scheduling.jobQuota.cpuPlaceholder",
            window,
            cx,
        );
        let job_mem_field = self.governor_tf(
            "gr-job-mem",
            "governor.scheduling.jobQuota.memoryPlaceholder",
            window,
            cx,
        );
        let when_cpu_field = self.governor_tf(
            "gr-when-cpu",
            "governor.rules.when.cpuPlaceholder",
            window,
            cx,
        );
        let when_mem_field = self.governor_tf(
            "gr-when-mem",
            "governor.rules.when.memoryPlaceholder",
            window,
            cx,
        );
        let when_secs_field = self.governor_tf(
            "gr-when-secs",
            "governor.rules.when.secsPlaceholder",
            window,
            cx,
        );
        let launch_program = self.governor_tf(
            "gr-launch-program",
            "governor.rules.launchProgram",
            window,
            cx,
        );
        let launch_args =
            self.governor_tf("gr-launch-args", "governor.rules.launchArgs", window, cx);
        let launch_command = self.governor_tf(
            "gr-launch-command",
            "governor.rules.launchCommand",
            window,
            cx,
        );

        let enabled_toggle = self.toggle(
            format!("gr-enabled-{id}"),
            label("governor.rules.enabled"),
            enabled,
            false,
            |this, v, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["enabled"] = json!(v);
                }
                cx.notify();
            },
            window,
            cx,
        );

        let priority_select = self.select(
            format!("gr-priority-{id}"),
            label("governor.rules.priorityLabel"),
            std::iter::once(label("governor.rules.unset"))
                .chain(
                    PRIORITIES
                        .iter()
                        .map(|p| label(&format!("governor.rules.priority.{p}"))),
                )
                .collect(),
            Some(priority_index.map_or(0, |i| i + 1)),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["priority"] = if index == 0 {
                        Value::Null
                    } else {
                        json!(PRIORITIES[index - 1])
                    };
                }
                cx.notify();
            },
            cx,
        );

        let efficiency_select = self.select(
            format!("gr-efficiency-{id}"),
            label("governor.rules.efficiency"),
            vec![
                label("governor.rules.unset"),
                label("governor.rules.efficiencyOn"),
                label("governor.rules.efficiencyOff"),
            ],
            Some(match efficiency {
                Value::Bool(true) => 1,
                Value::Bool(false) => 2,
                _ => 0,
            }),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["efficiency"] = match index {
                        1 => json!(true),
                        2 => json!(false),
                        _ => Value::Null,
                    };
                }
                cx.notify();
            },
            cx,
        );

        let io_select = self.select(
            format!("gr-io-{id}"),
            label("governor.rules.ioPriority"),
            std::iter::once(label("governor.rules.unset"))
                .chain(
                    SETTABLE_IO_PRIORITIES
                        .iter()
                        .map(|p| label(&format!("governor.scheduling.ioPriority.{p}"))),
                )
                .collect(),
            Some(io_index.map_or(0, |i| i + 1)),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["ioPriority"] = if index == 0 {
                        Value::Null
                    } else {
                        json!(SETTABLE_IO_PRIORITIES[index - 1])
                    };
                }
                cx.notify();
            },
            cx,
        );

        let mem_select = self.select(
            format!("gr-mem-{id}"),
            label("governor.rules.memoryPriority"),
            std::iter::once(label("governor.rules.unset"))
                .chain(
                    MEMORY_PRIORITIES
                        .iter()
                        .map(|p| label(&format!("governor.scheduling.memoryPriority.{p}"))),
                )
                .collect(),
            Some(mem_index.map_or(0, |i| i + 1)),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["memoryPriority"] = if index == 0 {
                        Value::Null
                    } else {
                        json!(MEMORY_PRIORITIES[index - 1])
                    };
                }
                cx.notify();
            },
            cx,
        );

        // 3-way Select (`Unset` / `Enabled` / `Disabled`), always interactive (`disabled: false`)!
        let boost_select = self.select(
            format!("gr-boost-{id}"),
            label("governor.scheduling.priorityBoost.label"),
            vec![
                label("governor.rules.unset"),
                label("governor.rules.boostEnabled"),
                label("governor.rules.boostDisabled"),
            ],
            Some(match boost {
                Some(true) => 1,
                Some(false) => 2,
                None => 0,
            }),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["priorityBoost"] = match index {
                        1 => json!(true),
                        2 => json!(false),
                        _ => Value::Null,
                    };
                }
                cx.notify();
            },
            cx,
        );

        let time_slice_select = self.select(
            format!("gr-time-slice-{id}"),
            label("governor.scheduling.timeSlice.label"),
            std::iter::once(label("governor.rules.unset"))
                .chain(
                    crate::frontend::scheduling_dialogs::TIME_SLICES
                        .iter()
                        .map(|(_, key)| label(&format!("governor.scheduling.timeSlice.{key}"))),
                )
                .collect(),
            Some(scheduling_index),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["schedulingClass"] = if index == 0 {
                        Value::Null
                    } else {
                        json!(crate::frontend::scheduling_dialogs::TIME_SLICES[index - 1].0)
                    };
                }
                cx.notify();
            },
            cx,
        );

        let core_rule_select = self.select(
            format!("gr-core-rule-{id}"),
            label("governor.rules.coreRule"),
            vec![
                label("governor.rules.unset"),
                label("governor.coreRule.foreground"),
                label("governor.coreRule.background"),
            ],
            Some(core_rule_index),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["coreRule"] = match index {
                        1 => json!("foreground"),
                        2 => json!("background"),
                        _ => Value::Null,
                    };
                }
                cx.notify();
            },
            cx,
        );

        let ideal_index = match ideal_kind {
            "any" => 1,
            "pCore" => 2,
            "eCore" => 3,
            "lpECore" => 4,
            "custom" => 5,
            _ => 0,
        };
        let ideal_select = self.select(
            format!("gr-ideal-{id}"),
            label("governor.scheduling.ideal.label"),
            vec![
                label("governor.rules.unset"),
                label("governor.scheduling.ideal.any"),
                label("governor.rules.ideal.pCore"),
                label("governor.rules.ideal.eCore"),
                label("governor.rules.ideal.lpECore"),
                label("governor.rules.ideal.custom"),
            ],
            Some(ideal_index),
            false,
            move |this, index, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    m.args["draft"]["ideal"] = match index {
                        1 => json!({"kind": "any"}),
                        2 => json!({"kind": "pCore"}),
                        3 => json!({"kind": "eCore"}),
                        4 => json!({"kind": "lpECore"}),
                        5 => {
                            let cpu = this
                                .overlay
                                .forms
                                .get("gr-ideal-custom")
                                .and_then(|f| f.read(cx).value().trim().parse::<u32>().ok())
                                .unwrap_or(0);
                            json!({"kind": "custom", "cpu": cpu})
                        }
                        _ => Value::Null,
                    };
                }
                cx.notify();
            },
            cx,
        );
        let ideal_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(ideal_select)
            .when(ideal_index == 5, |d| {
                d.child(div().w(px(110.)).child(ideal_custom_field))
            })
            .into_any_element();

        let affinity_chips = self.governor_rule_affinity_chips(id, cx);
        let affinity_pool = self.governor_rule_affinity_pool(cx);
        let cpu_sets_chips = self.governor_rule_cpu_sets_chips(id, cx);
        let cpu_sets_pool = self.governor_rule_cpu_sets_pool(cx);
        let thread_rules_ui = self.governor_thread_rules_editor(&draft["threads"], id, window, cx);

        let p = self.nav.palette;
        let hint = move |key: &str| {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label(key))
                .into_any_element()
        };

        let body = div()
            .pt(px(22.))
            .px(px(24.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.dialog_title(label("governor.rules.editTitle")))
            .when_some(modal.error.clone(), |d, err| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.danger)
                        .child(err),
                )
            })
            .child(self.field_row_block(
                label("governor.rules.name"),
                vec![
                    name_field.into_any_element(),
                    hint("governor.rules.nameHint"),
                ],
            ))
            .child(self.field_row_block(
                label("governor.rules.service"),
                vec![
                    service_field.into_any_element(),
                    hint("governor.rules.serviceHint"),
                ],
            ))
            .child(self.field_row(label("governor.rules.enabled"), enabled_toggle))
            .child(self.field_row_block(
                label("governor.rules.when.label"),
                vec![
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(126.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(theme::font(11.5))
                                        .text_color(p.muted)
                                        .child(label("governor.rules.when.cpuAbove")),
                                )
                                .child(when_cpu_field),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(136.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(theme::font(11.5))
                                        .text_color(p.muted)
                                        .child(label("governor.rules.when.memoryAbove")),
                                )
                                .child(when_mem_field),
                        )
                        .child(
                            div()
                                .w(px(116.))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(theme::font(11.5))
                                        .text_color(p.muted)
                                        .child(label("governor.rules.when.forSecs")),
                                )
                                .child(when_secs_field),
                        )
                        .into_any_element(),
                    hint("governor.rules.when.hint"),
                ],
            ))
            .child(self.field_row(label("governor.rules.priorityLabel"), priority_select))
            .child(self.field_row(label("governor.rules.efficiency"), efficiency_select))
            .child(self.field_row(label("governor.scheduling.ioPriority.label"), io_select))
            .child(self.field_row(
                label("governor.scheduling.memoryPriority.label"),
                mem_select,
            ))
            .child(self.field_row(
                label("governor.scheduling.priorityBoost.label"),
                boost_select,
            ))
            .child(self.field_row(label("governor.scheduling.ideal.label"), ideal_row))
            .child(self.field_row_block(
                label("governor.rules.jobQuota.label"),
                vec![
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(160.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(theme::font(11.5))
                                        .text_color(p.muted)
                                        .child(label("governor.scheduling.jobQuota.cpuCap")),
                                )
                                .child(job_cpu_field),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(160.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(theme::font(11.5))
                                        .text_color(p.muted)
                                        .child(label("governor.scheduling.jobQuota.memoryCap")),
                                )
                                .child(job_mem_field),
                        )
                        .into_any_element(),
                    hint("governor.scheduling.jobQuota.hint"),
                ],
            ))
            .child(self.field_row_block(
                label("governor.scheduling.timeSlice.label"),
                vec![
                    time_slice_select,
                    hint("governor.scheduling.timeSlice.hint"),
                ],
            ))
            .child(self.field_row_block(
                label("governor.rules.coreRule"),
                vec![core_rule_select, hint("governor.rules.coreRuleHint")],
            ))
            .child(self.field_row_block(
                label("governor.scheduling.affinity.label"),
                vec![
                    affinity_field.into_any_element(),
                    affinity_chips,
                    hint("governor.rules.affinityHint"),
                    affinity_pool,
                ],
            ))
            .child(self.field_row_block(
                label("governor.scheduling.cpuSets.label"),
                vec![
                    cpu_sets_field.into_any_element(),
                    cpu_sets_chips,
                    hint("governor.rules.cpuSetsHint"),
                    cpu_sets_pool,
                ],
            ))
            .child(thread_rules_ui)
            .child(
                div()
                    .pt(px(4.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_size(theme::font(13.))
                    .text_color(p.ink)
                    .child(label("governor.rules.launch")),
            )
            .child(self.field_row_block(
                label("governor.rules.launchProgram"),
                vec![
                    launch_program.into_any_element(),
                    hint("governor.rules.launchProgramHint"),
                ],
            ))
            .child(self.field_row_block(
                label("governor.rules.launchArgs"),
                vec![
                    launch_args.into_any_element(),
                    hint("governor.rules.launchArgsHint"),
                ],
            ))
            .child(self.field_row_block(
                label("governor.rules.launchCommand"),
                vec![
                    launch_command.into_any_element(),
                    hint("governor.rules.launchCommandHint"),
                ],
            ));

        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .child(
                        self.btn(
                            format!("modal-{id}-save"),
                            label("common.marks.save"),
                            None,
                            Tone::Accent,
                        )
                        .min_w(px(96.))
                        .track_focus(&self.primary_focus(id, cx))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.confirm_dialog(window, cx)),
                        ),
                    )
                    .child(
                        self.btn(
                            format!("modal-{id}-cancel"),
                            label("common.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .min_w(px(96.))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    ),
            ),
        )
    }

    fn governor_rule_affinity_chips(&self, modal_id: u64, cx: &mut Context<Self>) -> AnyElement {
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let active = number(&self.data["governor"], "activeProfile").max(0.) as usize;
        let saved_masks = values(&self.data["governor"]["profiles"][active]["masks"]).to_vec();

        let mut presets: Vec<(String, String)> =
            vec![(label("governor.rules.unset"), String::new())];
        let all_g0 = values(&topology["groups"])
            .first()
            .map(|g| ids(&g["cpuSets"]))
            .unwrap_or_default();
        if let Some(m) = group0_mask(&topology, &all_g0) {
            presets.push((label("governor.topology.all"), format!("0x{m:X}")));
        }
        for (field, key) in [
            ("pCores", "governor.topology.pCores"),
            ("eCores", "governor.topology.eCores"),
            ("lpECores", "governor.topology.lpECores"),
            ("withoutSmt", "governor.topology.withoutSmt"),
        ] {
            if field == "withoutSmt" && !boolean(&topology, "smt") {
                continue;
            }
            if let Some(m) = group0_mask(&topology, &ids(&topology[field])) {
                presets.push((label(key), format!("0x{m:X}")));
            }
        }
        for (idx, preset) in saved_masks.iter().enumerate() {
            let m = preset["mask"].as_u64().unwrap_or(0);
            if m != 0 {
                let name = text(preset, "name").trim();
                let chip_name = if name.is_empty() {
                    tr!("governor.masks.custom", index = idx + 1)
                } else {
                    name.to_owned()
                };
                presets.push((chip_name, format!("0x{m:X}")));
            }
        }

        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(presets.into_iter().enumerate().map(|(i, (name, hex))| {
                self.btn_small(
                    format!("gr-aff-chip-{modal_id}-{i}"),
                    name,
                    None,
                    Tone::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(input) = this.overlay.forms.get("gr-affinity").cloned() {
                        let val = hex.clone();
                        input.update(cx, |state, cx| state.set_value(val, window, cx));
                    }
                    cx.notify();
                }))
            }))
            .into_any_element()
    }

    fn governor_rule_cpu_sets_chips(&self, modal_id: u64, cx: &mut Context<Self>) -> AnyElement {
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let active = number(&self.data["governor"], "activeProfile").max(0.) as usize;
        let saved_masks = values(&self.data["governor"]["profiles"][active]["masks"]).to_vec();

        let mut presets: Vec<(String, String)> =
            vec![(label("governor.topology.all"), String::new())];
        for (field, key) in [
            ("pCores", "governor.topology.pCores"),
            ("eCores", "governor.topology.eCores"),
            ("lpECores", "governor.topology.lpECores"),
            ("withoutSmt", "governor.topology.withoutSmt"),
        ] {
            if field == "withoutSmt" && !boolean(&topology, "smt") {
                continue;
            }
            let set_ids = ids(&topology[field]);
            if !set_ids.is_empty() {
                let csv = set_ids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                presets.push((label(key), csv));
            }
        }
        for (idx, preset) in saved_masks.iter().enumerate() {
            let set_ids = ids(&preset["cpuSets"]);
            let m = preset["mask"].as_u64().unwrap_or(0);
            if !set_ids.is_empty() || m != 0 {
                let name = text(preset, "name").trim();
                let chip_name = if name.is_empty() {
                    tr!("governor.masks.custom", index = idx + 1)
                } else {
                    name.to_owned()
                };
                let csv = set_ids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                presets.push((chip_name, csv));
            }
        }

        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(presets.into_iter().enumerate().map(|(i, (name, csv))| {
                self.btn_small(
                    format!("gr-cs-chip-{modal_id}-{i}"),
                    name,
                    None,
                    Tone::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(input) = this.overlay.forms.get("gr-cpuSets").cloned() {
                        let val = csv.clone();
                        input.update(cx, |state, cx| state.set_value(val, window, cx));
                    }
                    cx.notify();
                }))
            }))
            .into_any_element()
    }

    /// Processor checkboxes for rule affinity; unchecking the last core clears back to Unset (`""`).
    fn governor_rule_affinity_pool(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let clusters = self.governor_clusters();
        let group_cpus = values(&self.data["cpuTopology"]["groups"])
            .first()
            .map(|group| ids(&group["cpuSets"]))
            .unwrap_or_default();
        if clusters.is_empty() || group_cpus.is_empty() {
            return div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("governor.common.loading"))
                .into_any_element();
        }
        let mask = self
            .overlay
            .forms
            .get("gr-affinity")
            .and_then(|input| parse_mask(&input.read(cx).value()))
            .unwrap_or(0);
        let mut grid = div().flex().flex_col().gap(px(6.));
        for (index, cpus) in clusters {
            let mut row = div().flex().flex_wrap().items_center().gap(px(10.)).child(
                div()
                    .flex_shrink_0()
                    .w(px(72.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!("governor.topology.cluster", index = index)),
            );
            for cpu in cpus {
                let Some(bit) = group_cpus.iter().position(|item| *item == cpu) else {
                    continue;
                };
                if bit >= 64 {
                    continue;
                }
                row = row.child(
                    Checkbox::new(format!("governor-rule-affinity-{cpu}"))
                        .text_size(theme::font(12.))
                        .label(SharedString::from(cpu.to_string()))
                        .checked(mask & (1u64 << bit) != 0)
                        .on_click(cx.listener(move |this, on, window, cx| {
                            let Some(input) = this.overlay.forms.get("gr-affinity").cloned() else {
                                return;
                            };
                            let current = parse_mask(&input.read(cx).value()).unwrap_or(0);
                            let next = if *on {
                                current | (1u64 << bit)
                            } else {
                                current & !(1u64 << bit)
                            };
                            // Unchecking the last core clears back to Unset (`""` -> `None`)!
                            let text_val = if next == 0 {
                                String::new()
                            } else {
                                format!("0x{next:X}")
                            };
                            input.update(cx, |state, cx| {
                                state.set_value(text_val, window, cx);
                            });
                            cx.notify();
                        })),
                );
            }
            grid = grid.child(row);
        }
        grid.into_any_element()
    }

    fn governor_rule_cpu_sets_pool(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let clusters = self.governor_clusters();
        let mut all: Vec<u32> = clusters.iter().flat_map(|(_, cpus)| cpus.clone()).collect();
        all.sort_unstable();
        all.dedup();
        if all.is_empty() {
            return div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("governor.common.loading"))
                .into_any_element();
        }
        let explicit = self
            .overlay
            .forms
            .get("gr-cpuSets")
            .map(|input| read_cpu_sets(&input.read(cx).value()))
            .unwrap_or_default();
        let selected = if explicit.is_empty() {
            all.clone()
        } else {
            explicit
        };
        let every = all.clone();
        let mut grid = div().flex().flex_col().gap(px(6.));
        for (index, cpus) in clusters {
            let mut row = div().flex().flex_wrap().items_center().gap(px(10.)).child(
                div()
                    .flex_shrink_0()
                    .w(px(72.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!("governor.topology.cluster", index = index)),
            );
            for cpu in cpus {
                let checked = selected.contains(&cpu);
                let every = every.clone();
                row = row.child(
                    Checkbox::new(format!("governor-rule-cpusets-{cpu}"))
                        .text_size(theme::font(12.))
                        .label(SharedString::from(cpu.to_string()))
                        .checked(checked)
                        .on_click(cx.listener(move |this, on, window, cx| {
                            let Some(input) = this.overlay.forms.get("gr-cpuSets").cloned() else {
                                return;
                            };
                            let text_val = input.read(cx).value().to_string();
                            let mut current = read_cpu_sets(&text_val);
                            if current.is_empty() {
                                current = every.clone();
                            }
                            if *on {
                                if !current.contains(&cpu) {
                                    current.push(cpu);
                                }
                            } else {
                                current.retain(|item| *item != cpu);
                            }
                            let next: Vec<u32> = every
                                .iter()
                                .copied()
                                .filter(|id| current.contains(id))
                                .collect();
                            let out = if next.is_empty() || next.len() == every.len() {
                                String::new()
                            } else {
                                next.iter()
                                    .map(u32::to_string)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            };
                            input.update(cx, |state, cx| {
                                state.set_value(out, window, cx);
                            });
                            cx.notify();
                        })),
                );
            }
            grid = grid.child(row);
        }
        grid.into_any_element()
    }

    /// `ThreadRule` list editor inside `governor_rule_dialog`.
    fn governor_thread_rules_editor(
        &mut self,
        threads: &Value,
        modal_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let list = values(threads).to_vec();
        let mut rows: Vec<AnyElement> = Vec::new();

        for (idx, tr_val) in list.iter().enumerate() {
            let uid = tr_val["uid"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("idx-{idx}"));
            let desc_key = format!("gr-tr-{uid}-desc");
            let mod_key = format!("gr-tr-{uid}-mod");
            let cpu_key = format!("gr-tr-{uid}-cpu");

            if !self.overlay.forms.contains_key(&desc_key) {
                self.form(&desc_key, text(tr_val, "description"), window, cx);
            }
            if !self.overlay.forms.contains_key(&mod_key) {
                self.form(&mod_key, text(tr_val, "module"), window, cx);
            }
            if !self.overlay.forms.contains_key(&cpu_key) {
                let init_cpu = if tr_val["ideal"]["kind"].as_str() == Some("custom") {
                    tr_val["ideal"]["cpu"]
                        .as_u64()
                        .map(|c| c.to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                self.form(&cpu_key, &init_cpu, window, cx);
            }

            let desc_in = self.overlay.forms.get(&desc_key).unwrap().clone();
            let mod_in = self.overlay.forms.get(&mod_key).unwrap().clone();
            let cpu_in = self.overlay.forms.get(&cpu_key).unwrap().clone();

            let desc_field = self.text_field(
                &desc_in,
                Input::new(&desc_in),
                Field::Boxed,
                SharedString::from(label("governor.rules.threadDescPlaceholder")),
                true,
                window,
                cx,
            );
            let mod_field = self.text_field(
                &mod_in,
                Input::new(&mod_in),
                Field::Boxed,
                SharedString::from(label("governor.rules.threadModulePlaceholder")),
                true,
                window,
                cx,
            );
            let cpu_field = self.text_field(
                &cpu_in,
                Input::new(&cpu_in).font_family(theme::MONO_FONT),
                Field::Boxed,
                SharedString::from(label("governor.rules.idealCustomPlaceholder")),
                true,
                window,
                cx,
            );

            let prio_opt = tr_val["priority"].as_i64().and_then(|v| {
                THREAD_PRIORITIES
                    .iter()
                    .position(|(lvl, _)| i64::from(*lvl) == v)
            });
            let uid_prio = uid.clone();
            let prio_select = self.select(
                format!("gr-tr-{modal_id}-{uid}-prio"),
                label("governor.threads.priority"),
                std::iter::once(label("governor.rules.unset"))
                    .chain(
                        THREAD_PRIORITIES
                            .iter()
                            .map(|(_, k)| label(&format!("governor.threads.priorityLevels.{k}"))),
                    )
                    .collect(),
                Some(prio_opt.map_or(0, |i| i + 1)),
                false,
                move |this, sel, _window, cx| {
                    if let Some(m) = this.overlay.modal.as_mut()
                        && let Some(arr) = m.args["draft"]["threads"].as_array_mut()
                        && let Some(slot) = arr
                            .iter_mut()
                            .find(|t| t["uid"].as_str() == Some(&uid_prio))
                    {
                        slot["priority"] = if sel == 0 {
                            Value::Null
                        } else {
                            json!(THREAD_PRIORITIES[sel - 1].0)
                        };
                    }
                    cx.notify();
                },
                cx,
            );

            let boost_val = tr_val["boost"].as_bool();
            let uid_boost = uid.clone();
            let boost_select = self.select(
                format!("gr-tr-{modal_id}-{uid}-boost"),
                label("governor.threads.boost"),
                vec![
                    label("governor.rules.unset"),
                    label("governor.rules.boostEnabled"),
                    label("governor.rules.boostDisabled"),
                ],
                Some(match boost_val {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 0,
                }),
                false,
                move |this, sel, _window, cx| {
                    if let Some(m) = this.overlay.modal.as_mut()
                        && let Some(arr) = m.args["draft"]["threads"].as_array_mut()
                        && let Some(slot) = arr
                            .iter_mut()
                            .find(|t| t["uid"].as_str() == Some(&uid_boost))
                    {
                        slot["boost"] = match sel {
                            1 => json!(true),
                            2 => json!(false),
                            _ => Value::Null,
                        };
                    }
                    cx.notify();
                },
                cx,
            );

            let ideal_kind = tr_val["ideal"]["kind"].as_str().unwrap_or("");
            let ideal_sel_idx = match ideal_kind {
                "any" => 1,
                "pCore" => 2,
                "eCore" => 3,
                "lpECore" => 4,
                "custom" => 5,
                _ => 0,
            };
            let uid_ideal = uid.clone();
            let cpu_key_for_sel = cpu_key.clone();
            let ideal_select = self.select(
                format!("gr-tr-{modal_id}-{uid}-ideal"),
                label("governor.scheduling.ideal.label"),
                vec![
                    label("governor.rules.unset"),
                    label("governor.scheduling.ideal.any"),
                    label("governor.rules.ideal.pCore"),
                    label("governor.rules.ideal.eCore"),
                    label("governor.rules.ideal.lpECore"),
                    label("governor.rules.ideal.custom"),
                ],
                Some(ideal_sel_idx),
                false,
                move |this, sel, _window, cx| {
                    let custom_cpu = this
                        .overlay
                        .forms
                        .get(&cpu_key_for_sel)
                        .and_then(|f| f.read(cx).value().trim().parse::<u32>().ok())
                        .unwrap_or(0);
                    if let Some(m) = this.overlay.modal.as_mut()
                        && let Some(arr) = m.args["draft"]["threads"].as_array_mut()
                        && let Some(slot) = arr
                            .iter_mut()
                            .find(|t| t["uid"].as_str() == Some(&uid_ideal))
                    {
                        slot["ideal"] = match sel {
                            1 => json!({"kind": "any"}),
                            2 => json!({"kind": "pCore"}),
                            3 => json!({"kind": "eCore"}),
                            4 => json!({"kind": "lpECore"}),
                            5 => json!({"kind": "custom", "cpu": custom_cpu}),
                            _ => Value::Null,
                        };
                    }
                    cx.notify();
                },
                cx,
            );

            let uid_del = uid.clone();
            let del_btn = self
                .btn_small_glyph(
                    format!("gr-tr-{modal_id}-{uid}-del"),
                    "",
                    "TrashIcon",
                    16.,
                    Tone::Ghost,
                )
                .on_click(cx.listener(move |this, _, _window, cx| {
                    if let Some(m) = this.overlay.modal.as_mut()
                        && let Some(arr) = m.args["draft"]["threads"].as_array_mut()
                    {
                        arr.retain(|t| t["uid"].as_str() != Some(&uid_del));
                    }
                    for suffix in ["desc", "mod", "cpu"] {
                        this.overlay
                            .forms
                            .remove(&format!("gr-tr-{uid_del}-{suffix}"));
                    }
                    cx.notify();
                }));

            rows.push(
                div()
                    .p(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.control_face)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(desc_field))
                            .child(div().flex_1().min_w_0().child(mod_field))
                            .child(del_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(prio_select)
                            .child(boost_select)
                            .child(ideal_select)
                            .when(ideal_sel_idx == 5, |d| {
                                d.child(div().w(px(96.)).child(cpu_field))
                            }),
                    )
                    .into_any_element(),
            );
        }

        let add_tr = self
            .btn_small(
                format!("gr-tr-{modal_id}-add"),
                label("governor.rules.addThreadRule"),
                Some("PlusIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    let mut list = values(&m.args["draft"]["threads"]).to_vec();
                    list.push(json!({
                        "uid": next_uid("tr"),
                        "description": "",
                        "module": "",
                        "priority": Value::Null,
                        "boost": Value::Null,
                        "ideal": Value::Null,
                    }));
                    m.args["draft"]["threads"] = Value::Array(list);
                }
                cx.notify();
            }));

        self.field_row_block(
            label("governor.rules.threadRules"),
            vec![
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("governor.rules.threadRulesHint"))
                    .into_any_element(),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(rows)
                    .child(div().flex().child(add_tr))
                    .into_any_element(),
            ],
        )
    }

    /// Reads the rule draft back from forms and saves the active profile.
    pub(in crate::frontend) fn save_governor_rule(
        &mut self,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut draft = modal.args["draft"].clone();
        let read = |forms: &HashMap<String, Entity<InputState>>, key: &str| {
            forms
                .get(key)
                .map(|f| f.read(cx).value().trim().to_string())
                .unwrap_or_default()
        };
        draft["name"] = json!(read(&self.overlay.forms, "gr-name"));
        let service = read(&self.overlay.forms, "gr-service");
        draft["service"] = if service.is_empty() {
            Value::Null
        } else {
            json!(service)
        };
        let affinity = read(&self.overlay.forms, "gr-affinity");
        draft["affinity"] = parse_mask(&affinity)
            .filter(|&m| m != 0)
            .map(|m| json!(m))
            .unwrap_or(Value::Null);
        let cpu_sets = read_cpu_sets(&read(&self.overlay.forms, "gr-cpuSets"));
        draft["cpuSets"] = if cpu_sets.is_empty() {
            Value::Null
        } else {
            json!(cpu_sets)
        };
        if draft["ideal"]["kind"].as_str() == Some("custom") {
            let custom_cpu = read(&self.overlay.forms, "gr-ideal-custom")
                .parse::<u32>()
                .unwrap_or(0);
            draft["ideal"] = json!({"kind": "custom", "cpu": custom_cpu});
        }

        let job_cpu_raw = read(&self.overlay.forms, "gr-job-cpu");
        if job_cpu_raw.is_empty() {
            draft["cpuCap"] = Value::Null;
        } else {
            let Ok(v) = job_cpu_raw.parse::<f32>() else {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.scheduling.jobQuota.invalidCpu"));
                }
                window.refresh();
                cx.notify();
                return;
            };
            if !v.is_finite() || !(0.1..=100.0).contains(&v) {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.scheduling.jobQuota.invalidCpu"));
                }
                window.refresh();
                cx.notify();
                return;
            }
            draft["cpuCap"] = json!((v * 10.0).round() / 10.0);
        }

        let job_mem_raw = read(&self.overlay.forms, "gr-job-mem");
        if job_mem_raw.is_empty() {
            draft["memoryCapMb"] = Value::Null;
        } else {
            let Ok(v) = job_mem_raw.parse::<u64>() else {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.scheduling.jobQuota.invalidMemory"));
                }
                window.refresh();
                cx.notify();
                return;
            };
            if v == 0 || v > 16 * 1024 * 1024 {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.scheduling.jobQuota.invalidMemory"));
                }
                window.refresh();
                cx.notify();
                return;
            }
            draft["memoryCapMb"] = json!(v);
        }

        let when_cpu_raw = read(&self.overlay.forms, "gr-when-cpu");
        let when_mem_raw = read(&self.overlay.forms, "gr-when-mem");
        let when_secs_raw = read(&self.overlay.forms, "gr-when-secs");
        let when_cpu = if when_cpu_raw.is_empty() {
            None
        } else {
            let Ok(v) = when_cpu_raw.parse::<f32>() else {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.rules.when.invalid"));
                }
                window.refresh();
                cx.notify();
                return;
            };
            if !v.is_finite() || !(0.1..=100.0).contains(&v) {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.rules.when.invalid"));
                }
                window.refresh();
                cx.notify();
                return;
            }
            Some((v * 10.0).round() / 10.0)
        };
        let when_mem = if when_mem_raw.is_empty() {
            None
        } else {
            let Ok(v) = when_mem_raw.parse::<u64>() else {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.rules.when.invalid"));
                }
                window.refresh();
                cx.notify();
                return;
            };
            if v == 0 || v > 16 * 1024 * 1024 {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.rules.when.invalid"));
                }
                window.refresh();
                cx.notify();
                return;
            }
            Some(v)
        };
        let when_secs = if when_secs_raw.is_empty() {
            0u32
        } else {
            let Ok(v) = when_secs_raw.parse::<u32>() else {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.rules.when.invalid"));
                }
                window.refresh();
                cx.notify();
                return;
            };
            if v > 86_400 {
                if let Some(m) = self.overlay.modal.as_mut() {
                    m.error = Some(label("governor.rules.when.invalid"));
                }
                window.refresh();
                cx.notify();
                return;
            }
            v
        };
        draft["when"] = if when_cpu.is_some() || when_mem.is_some() {
            json!({
                "cpuAbove": when_cpu,
                "memoryAboveMb": when_mem,
                "forSecs": when_secs,
            })
        } else {
            Value::Null
        };

        let program = read(&self.overlay.forms, "gr-launch-program");
        let arguments = read(&self.overlay.forms, "gr-launch-args");
        let command = read(&self.overlay.forms, "gr-launch-command");
        draft["launch"] = if program.is_empty() && command.is_empty() {
            Value::Null
        } else {
            json!({"program": program, "arguments": arguments, "command": command})
        };

        let saved_threads: Vec<Value> = values(&draft["threads"])
            .iter()
            .filter_map(|tr_item| {
                let uid = tr_item["uid"].as_str().unwrap_or("");
                let desc = read(&self.overlay.forms, &format!("gr-tr-{uid}-desc"));
                let module = read(&self.overlay.forms, &format!("gr-tr-{uid}-mod"));
                let mut ideal = tr_item["ideal"].clone();
                if ideal["kind"].as_str() == Some("custom") {
                    let cpu = read(&self.overlay.forms, &format!("gr-tr-{uid}-cpu"))
                        .parse::<u32>()
                        .unwrap_or(0);
                    ideal = json!({"kind": "custom", "cpu": cpu});
                }
                let prio = tr_item["priority"].clone();
                let boost = tr_item["boost"].clone();
                if prio.is_null() && boost.is_null() && ideal.is_null() {
                    return None;
                }
                Some(json!({
                    "description": desc,
                    "module": module,
                    "priority": prio,
                    "boost": boost,
                    "ideal": ideal,
                    "cpuSets": tr_item["cpuSets"].clone(),
                }))
            })
            .collect();
        draft["threads"] = Value::Array(saved_threads);

        cleanup_forms_with_prefix(&mut self.overlay.forms, "gr-tr-");

        let game_mode = boolean(&modal.args, "gameMode");
        let active = number(&self.data["governor"], "activeProfile").max(0.) as usize;
        let mut profile = self.data["governor"]["profiles"][active].clone();
        let key = if game_mode { "gamemodeRules" } else { "rules" };
        let rule_id = text(&draft, "id").to_owned();
        let mut list = values(&profile[key]).to_vec();
        if let Some(slot) = list.iter_mut().find(|r| text(r, "id") == rule_id) {
            *slot = draft;
        } else {
            list.push(draft);
        }
        profile[key] = Value::Array(list);
        self.close_overlay(window, cx);
        self.request_save_profile(profile, RequestMeta::default(), window, cx);
    }

    /// Renders the Game Mode launch actions editor modal.
    pub(in crate::frontend) fn governor_gamemode_dialog(
        &mut self,
        dialog: Dialog,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let id = modal.id;
        let on_enable = values(&modal.args["draft"]["onEnable"]).to_vec();
        let on_disable = values(&modal.args["draft"]["onDisable"]).to_vec();

        let enable_body =
            self.governor_gamemode_list(&on_enable, "en", "governor.gamemode.onEnable", window, cx);
        let disable_body = self.governor_gamemode_list(
            &on_disable,
            "dis",
            "governor.gamemode.onDisable",
            window,
            cx,
        );

        let body = div()
            .pt(px(22.))
            .px(px(24.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.dialog_title(label("governor.gamemode.launchesTitle")))
            .child(enable_body)
            .child(disable_body);

        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .child(
                        self.btn(
                            format!("modal-{id}-save"),
                            label("common.marks.save"),
                            None,
                            Tone::Accent,
                        )
                        .min_w(px(96.))
                        .track_focus(&self.primary_focus(id, cx))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.confirm_dialog(window, cx)),
                        ),
                    )
                    .child(
                        self.btn(
                            format!("modal-{id}-cancel"),
                            label("common.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .min_w(px(96.))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    ),
            ),
        )
    }

    fn governor_gamemode_list(
        &mut self,
        list: &[Value],
        prefix: &str,
        title_key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let prefix_owned = prefix.to_owned();
        let mut rows: Vec<AnyElement> = Vec::new();
        for action in list {
            let aid = action["id"].as_str().unwrap_or("x").to_owned();
            let program_key = format!("gm-{prefix}-{aid}-program");
            let args_key = format!("gm-{prefix}-{aid}-arguments");
            let cmd_key = format!("gm-{prefix}-{aid}-command");
            if !self.overlay.forms.contains_key(&program_key) {
                self.form(&program_key, text(action, "program"), window, cx);
            }
            if !self.overlay.forms.contains_key(&args_key) {
                self.form(&args_key, text(action, "arguments"), window, cx);
            }
            if !self.overlay.forms.contains_key(&cmd_key) {
                self.form(&cmd_key, text(action, "command"), window, cx);
            }
            let program_input = self.overlay.forms.get(&program_key).unwrap().clone();
            let args_input = self.overlay.forms.get(&args_key).unwrap().clone();
            let cmd_input = self.overlay.forms.get(&cmd_key).unwrap().clone();

            // Localized placeholders (`label(...)`), never raw catalog keys!
            let program_field = self.text_field(
                &program_input,
                Input::new(&program_input),
                Field::Boxed,
                SharedString::from(label("governor.rules.launchProgram")),
                true,
                window,
                cx,
            );
            let args_field = self.text_field(
                &args_input,
                Input::new(&args_input),
                Field::Boxed,
                SharedString::from(label("governor.rules.launchArgs")),
                true,
                window,
                cx,
            );
            let cmd_field = self.text_field(
                &cmd_input,
                Input::new(&cmd_input),
                Field::Boxed,
                SharedString::from(label("governor.rules.launchCommand")),
                true,
                window,
                cx,
            );
            let prefix_for_del = prefix_owned.clone();
            let aid_for_del = aid.clone();
            let del = self
                .btn_small_glyph(
                    format!("gm-{prefix}-{aid}-del"),
                    "",
                    "TrashIcon",
                    16.,
                    Tone::Ghost,
                )
                .on_click(cx.listener(move |this, _, _window, cx| {
                    if let Some(m) = this.overlay.modal.as_mut() {
                        let key = if prefix_for_del == "en" {
                            "onEnable"
                        } else {
                            "onDisable"
                        };
                        if let Some(arr) = m.args["draft"][key].as_array_mut() {
                            arr.retain(|a| a["id"].as_str() != Some(&aid_for_del));
                        }
                        for field in ["program", "arguments", "command"] {
                            this.overlay
                                .forms
                                .remove(&format!("gm-{prefix_for_del}-{aid_for_del}-{field}"));
                        }
                    }
                    cx.notify();
                }));

            rows.push(
                div()
                    .p(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.control_face)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(program_field.into_any_element())
                    .child(args_field.into_any_element())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(cmd_field.into_any_element()))
                            .child(del),
                    )
                    .into_any_element(),
            );
        }

        let prefix_for_add = prefix_owned.clone();
        let add = self
            .btn_small(
                format!("gm-{prefix}-add"),
                label("governor.gamemode.addAction"),
                Some("PlusIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, _window, cx| {
                if let Some(m) = this.overlay.modal.as_mut() {
                    let key = if prefix_for_add == "en" {
                        "onEnable"
                    } else {
                        "onDisable"
                    };
                    let mut list = values(&m.args["draft"][key]).to_vec();
                    list.push(json!({
                        "id": next_uid("gm"),
                        "program": "",
                        "arguments": "",
                        "command": "",
                    }));
                    m.args["draft"][key] = Value::Array(list);
                }
                cx.notify();
            }));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label(title_key)),
            )
            .children(rows)
            .child(div().flex().child(add))
            .into_any_element()
    }

    pub(in crate::frontend) fn save_governor_gamemode(
        &mut self,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = &modal.args["draft"];
        let read_list = |forms: &HashMap<String, Entity<InputState>>,
                         prefix: &str,
                         list: &[Value]|
         -> Vec<LaunchAction> {
            list.iter()
                .filter_map(|action| {
                    let aid = action["id"].as_str().unwrap_or("x");
                    let program = forms
                        .get(&format!("gm-{prefix}-{aid}-program"))
                        .map(|f| f.read(cx).value().trim().to_string())
                        .unwrap_or_default();
                    let arguments = forms
                        .get(&format!("gm-{prefix}-{aid}-arguments"))
                        .map(|f| f.read(cx).value().trim().to_string())
                        .unwrap_or_default();
                    let command = forms
                        .get(&format!("gm-{prefix}-{aid}-command"))
                        .map(|f| f.read(cx).value().trim().to_string())
                        .unwrap_or_default();
                    let out = LaunchAction {
                        program,
                        arguments,
                        command,
                    };
                    (!out.is_empty()).then_some(out)
                })
                .collect()
        };
        let on_enable = read_list(&self.overlay.forms, "en", values(&draft["onEnable"]));
        let on_disable = read_list(&self.overlay.forms, "dis", values(&draft["onDisable"]));

        cleanup_forms_with_prefix(&mut self.overlay.forms, "gm-en-");
        cleanup_forms_with_prefix(&mut self.overlay.forms, "gm-dis-");

        self.close_overlay(window, cx);
        self.request(
            AppCommand::SetGamemodeActions {
                on_enable,
                on_disable,
            },
            Some("governor"),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Renders the mask preset editor modal.
    pub(in crate::frontend) fn governor_mask_dialog(
        &mut self,
        dialog: Dialog,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let id = modal.id;
        let core_isolation = text(&modal.args, "role") == "coreIsolation";
        let draft = modal.args["draft"].clone();
        let mask = draft["mask"].as_u64().unwrap_or(0);
        let chips = self.governor_mask_chips(id, cx);
        let pool = self.governor_mask_pool(&draft, cx);

        let mut body = div()
            .pt(px(22.))
            .px(px(24.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.dialog_title(label(if core_isolation {
                "governor.coreIsolation.editTitle"
            } else {
                "governor.masks.editTitle"
            })))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .child(label(if core_isolation {
                        "governor.coreIsolation.hint"
                    } else {
                        "governor.masks.selectHint"
                    })),
            );
        if core_isolation {
            body = body.child(chips);
        } else {
            let name_field = self.governor_tf("gmask-name", "governor.masks.name", window, cx);
            body = body
                .child(self.field_row(label("governor.masks.name"), name_field.into_any_element()))
                .child(chips);
        }
        let body = body
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label("governor.masks.cpus"))
                    .child(pool),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .child(tr!("governor.masks.current", mask = format!("0x{mask:X}"))),
            );

        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .child(
                        self.btn(
                            format!("modal-{id}-save"),
                            label("common.marks.save"),
                            None,
                            Tone::Accent,
                        )
                        .min_w(px(96.))
                        .track_focus(&self.primary_focus(id, cx))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.confirm_dialog(window, cx)),
                        ),
                    )
                    .child(
                        self.btn(
                            format!("modal-{id}-cancel"),
                            label("common.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .min_w(px(96.))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    ),
            ),
        )
    }

    fn governor_mask_chips(&self, modal_id: u64, cx: &mut Context<Self>) -> AnyElement {
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let group_cpus = values(&topology["groups"])
            .first()
            .map(|g| ids(&g["cpuSets"]))
            .unwrap_or_default();
        let mut presets: Vec<(String, u64, Vec<u32>)> = Vec::new();
        if let Some(m) = group0_mask(&topology, &group_cpus) {
            presets.push((label("governor.topology.all"), m, Vec::new()));
        }
        for (field, key) in [
            ("pCores", "governor.topology.pCores"),
            ("eCores", "governor.topology.eCores"),
            ("lpECores", "governor.topology.lpECores"),
            ("withoutSmt", "governor.topology.withoutSmt"),
        ] {
            if field == "withoutSmt" && !boolean(&topology, "smt") {
                continue;
            }
            let set_ids = ids(&topology[field]);
            if let Some(m) = group0_mask(&topology, &set_ids) {
                presets.push((label(key), m, set_ids));
            }
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(presets.into_iter().enumerate().map(|(i, (name, m, sets))| {
                self.btn_small(
                    format!("gmask-chip-{modal_id}-{i}"),
                    name,
                    None,
                    Tone::Ghost,
                )
                .on_click(cx.listener(move |this, _, _window, cx| {
                    if let Some(modal) = this.overlay.modal.as_mut() {
                        modal.args["draft"]["mask"] = json!(m);
                        modal.args["draft"]["cpuSets"] = json!(sets.clone());
                    }
                    cx.notify();
                }))
            }))
            .into_any_element()
    }

    fn governor_mask_pool(&mut self, draft: &Value, cx: &mut Context<Self>) -> Div {
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let p = self.nav.palette;
        let group_cpus = values(&topology["groups"])
            .first()
            .map(|group| ids(&group["cpuSets"]))
            .unwrap_or_default();
        let clusters = values(&topology["clusters"]);
        if clusters.is_empty() || group_cpus.is_empty() {
            return div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("governor.common.loading"));
        }
        let mask = draft["mask"].as_u64().unwrap_or(0);
        let mut grid = div().flex().flex_col().gap(px(6.));
        for (position, cluster) in clusters.iter().enumerate() {
            let cpus = ids(&cluster["cpuSets"]);
            if cpus.is_empty() {
                continue;
            }
            let index = cluster["index"].as_u64().unwrap_or(position as u64);
            let mut row = div().flex().flex_wrap().items_center().gap(px(10.)).child(
                div()
                    .flex_shrink_0()
                    .w(px(72.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!("governor.topology.cluster", index = index)),
            );
            for cpu in cpus {
                let Some(bit) = group_cpus.iter().position(|item| *item == cpu) else {
                    continue;
                };
                if bit >= 64 {
                    continue;
                }
                let group_now = group_cpus.clone();
                row = row.child(
                    Checkbox::new(format!("governor-mask-pool-{cpu}"))
                        .text_size(theme::font(12.))
                        .label(SharedString::from(cpu.to_string()))
                        .checked(mask & (1u64 << bit) != 0)
                        .on_click(cx.listener(move |this, on, _window, cx| {
                            let Some(modal) = this.overlay.modal.as_mut() else {
                                return;
                            };
                            let draft = &mut modal.args["draft"];
                            let current = draft["mask"].as_u64().unwrap_or(0);
                            let next = if *on {
                                current | (1u64 << bit)
                            } else {
                                current & !(1u64 << bit)
                            };
                            let sets: Vec<u32> = group_now
                                .iter()
                                .take(64)
                                .enumerate()
                                .filter(|(idx, _)| next & (1u64 << idx) != 0)
                                .map(|(_, cpu)| *cpu)
                                .collect();
                            let sets = if sets.len() == group_now.len() {
                                Vec::new()
                            } else {
                                sets
                            };
                            draft["mask"] = json!(next);
                            draft["cpuSets"] = json!(sets);
                            cx.notify();
                        })),
                );
            }
            grid = grid.child(row);
        }
        grid
    }

    pub(in crate::frontend) fn save_governor_mask(
        &mut self,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = modal.args["index"].as_u64().unwrap_or(0) as usize;
        let raw_name = self
            .overlay
            .forms
            .get("gmask-name")
            .map(|f| f.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let name = if raw_name.is_empty() {
            tr!("governor.masks.custom", index = index + 1)
        } else {
            raw_name
        };
        let mask_id = {
            let existing = text(&modal.args["draft"], "id");
            if existing.is_empty() {
                next_uid("mask")
            } else {
                existing.to_owned()
            }
        };
        let mask = modal.args["draft"]["mask"].as_u64().unwrap_or(0);
        let cpu_sets = values(&modal.args["draft"]["cpuSets"]).to_vec();
        let entry = json!({"id": mask_id, "name": name, "mask": mask, "cpuSets": cpu_sets});

        let active = number(&self.data["governor"], "activeProfile").max(0.) as usize;
        let mut profile = self.data["governor"]["profiles"][active].clone();
        let mut list = values(&profile["masks"]).to_vec();
        if index < list.len() {
            list[index] = entry;
        } else {
            list.push(entry);
        }
        profile["masks"] = Value::Array(list);
        self.close_overlay(window, cx);
        self.request_save_profile(profile, RequestMeta::default(), window, cx);
    }

    pub(in crate::frontend) fn save_governor_core_isolation(
        &mut self,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mask = modal.args["draft"]["mask"].as_u64().unwrap_or(0);
        let active = number(&self.data["governor"], "activeProfile").max(0.) as usize;
        let mut profile = self.data["governor"]["profiles"][active].clone();
        profile["coreIsolationMask"] = json!(mask);
        self.close_overlay(window, cx);
        self.request_save_profile(profile, RequestMeta::default(), window, cx);
    }
}
