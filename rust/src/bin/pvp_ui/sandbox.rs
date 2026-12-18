//! Sandbox Developer Panel for `microautochess-pvp-ui` (Phases S1–S3).
//!
//! Renders a collapsible, resizable floating `egui::Window` (or left-docked
//! `egui::SidePanel`) toggled with `F1` or the `Dev Panel` button when Sandbox
//! Mode is enabled. All mutations go through `PvPGameManager::dev_*` helpers
//! in `microautochess::sandbox`.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use microautochess::items::ItemType;
use microautochess::manager::PvPGameManager;
use microautochess::sandbox::{SpawnDest, SpawnUnitOpts};
use microautochess::traits::TraitType;
use microautochess::types::{PvPGamePhase, UnitRarity, UnitType};
use microautochess::UnitRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SandboxTab {
    Units,
    Items,
    Player,
    Combat,
    State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetMode {
    FollowViewed,
    Player(i32),
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CostFilter {
    All,
    Cost(i32),
    High,
    Tokens,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpawnDestSel {
    Bench,
    Board,
    Shop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemCategory {
    All,
    Components,
    Combined,
    Emblems,
    Consumables,
    Special,
}

/// Read-only view context passed by `PvPUi` when rendering the sandbox panel.
pub(crate) struct SandboxViewCtx<'a> {
    pub mgr_rc: &'a Rc<RefCell<PvPGameManager>>,
    pub view_seat: i32,
    pub combat_host: Option<i32>,
    pub selected_unit: Option<(i32, UnitRef, String)>,
    pub paused: bool,
    pub current_fps: f64,
    pub base_fps: f64,
    pub freeze_bots: bool,
}

/// Actions requested by the sandbox panel that `PvPUi` applies to its own state.
#[derive(Default)]
pub(crate) struct SandboxOutput {
    pub scout_seat: Option<i32>,
    pub status: Option<String>,
    pub start_combat: bool,
    pub step_frames: usize,
    pub instant_resolve: bool,
    pub abort_combat: bool,
    pub set_speed_mult: Option<f64>,
    pub set_freeze_bots: Option<bool>,
    pub save_snapshot: bool,
    pub load_snapshot: bool,
    pub restart_match: bool,
    pub back_to_setup: bool,
    pub clear_selection: bool,
}

pub(crate) struct SandboxState {
    pub enabled: bool,
    pub open: bool,
    pub docked: bool,
    pub edit_any_seat: bool,
    window_rect: Option<egui::Rect>,
    tab: SandboxTab,
    target_mode: TargetMode,
    // Units tab
    unit_search: String,
    trait_filter: Option<String>,
    cost_filter: CostFilter,
    only_unlockable: bool,
    star_level: i32,
    spawn_count: i32,
    spawn_dest: SpawnDestSel,
    ignore_board_cap: bool,
    auto_combine: bool,
    ignore_pool: bool,
    // Items tab
    item_search: String,
    item_category: ItemCategory,
    equip_on_selected: bool,
    // Player tab
    count_free_reroll: bool,
    bonus_trait_pick: Option<String>,
    // Combat / Flow tab
    jump_round: i32,
    pair_p1: i32,
    pair_p2: i32,
    pair_ghost: bool,
    snapshot: Option<PvPGameManager>,
    snapshot_meta: Option<(i32, usize)>,
    // State tab
    new_counter_key: String,
    new_counter_val: f64,
    new_flag: String,
    new_overlay_x: i32,
    new_overlay_y: i32,
    new_overlay_tag: String,
    // Last status feedback
    status: String,
}

impl SandboxState {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            open: enabled,
            docked: false,
            edit_any_seat: false,
            window_rect: None,
            tab: SandboxTab::Units,
            target_mode: TargetMode::FollowViewed,
            unit_search: String::new(),
            trait_filter: None,
            cost_filter: CostFilter::All,
            only_unlockable: false,
            star_level: 1,
            spawn_count: 1,
            spawn_dest: SpawnDestSel::Bench,
            ignore_board_cap: false,
            auto_combine: true,
            ignore_pool: true,
            item_search: String::new(),
            item_category: ItemCategory::All,
            equip_on_selected: false,
            count_free_reroll: true,
            bonus_trait_pick: None,
            jump_round: 1,
            pair_p1: 1,
            pair_p2: 2,
            pair_ghost: false,
            snapshot: None,
            snapshot_meta: None,
            new_counter_key: String::new(),
            new_counter_val: 0.0,
            new_flag: String::new(),
            new_overlay_x: 0,
            new_overlay_y: 0,
            new_overlay_tag: "spotlight_hex".to_string(),
            status: String::new(),
        }
    }

    pub fn store_snapshot(&mut self, mgr: PvPGameManager) {
        self.snapshot_meta = Some((mgr.current_round, mgr.all_player_ids().len()));
        self.snapshot = Some(mgr);
    }

    pub fn clone_snapshot(&self) -> Option<PvPGameManager> {
        self.snapshot.as_ref().map(|m| m.fork())
    }

    pub fn clear_snapshot(&mut self) {
        self.snapshot = None;
        self.snapshot_meta = None;
    }

    pub fn clear_window_rect(&mut self) {
        self.window_rect = None;
    }

    /// True when the dev panel is open and the pointer is over it or an open popup
    /// (e.g. the trait ComboBox dropdown).
    pub fn contains_pointer(&self, ctx: &egui::Context) -> bool {
        if !self.enabled || !self.open {
            return false;
        }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()))
        else {
            return false;
        };
        if self.window_rect.map(|r| r.contains(p)).unwrap_or(false) {
            return true;
        }
        ctx.layer_id_at(p)
            .map(|l| l.order >= egui::Order::Middle)
            .unwrap_or(false)
    }

    fn set_status(&mut self, msg: String, out: &mut SandboxOutput) {
        self.status = msg.clone();
        out.status = Some(msg);
    }

    fn resolve_targets(&self, all_ids: &[i32], view_seat: i32) -> Vec<i32> {
        match self.target_mode {
            TargetMode::All => all_ids.to_vec(),
            TargetMode::FollowViewed => {
                if all_ids.contains(&view_seat) {
                    vec![view_seat]
                } else {
                    all_ids.first().copied().into_iter().collect()
                }
            }
            TargetMode::Player(pid) => {
                if all_ids.contains(&pid) {
                    vec![pid]
                } else {
                    all_ids.first().copied().into_iter().collect()
                }
            }
        }
    }

    /// Render as a left-docked `egui::SidePanel` (must be called before `CentralPanel`).
    pub fn show_docked(&mut self, ctx: &egui::Context, vctx: &SandboxViewCtx<'_>) -> SandboxOutput {
        let mut out = SandboxOutput::default();
        if !self.enabled || !self.open || !self.docked {
            return out;
        }
        let screen = ctx.screen_rect();
        let max_w = (screen.width() * 0.48).max(260.0);
        let def_w = 340.0f32.min(max_w);
        let inner = egui::SidePanel::left("sandbox_dev_panel_docked")
            .default_width(def_w)
            .width_range(240.0..=max_w)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Sandbox Dev Panel (F1)").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            self.open = false;
                        }
                    });
                });
                ui.separator();
                self.render_contents(ui, vctx, &mut out);
            });
        self.window_rect = if self.open && self.docked {
            Some(inner.response.rect)
        } else {
            None
        };
        out
    }

    /// Render as a floating, draggable, resizable `egui::Window`.
    pub fn show_floating(
        &mut self,
        ctx: &egui::Context,
        vctx: &SandboxViewCtx<'_>,
    ) -> SandboxOutput {
        let mut out = SandboxOutput::default();
        if !self.enabled || !self.open || self.docked {
            if !self.open || !self.enabled {
                self.window_rect = None;
            }
            return out;
        }

        let mut open = self.open;
        let screen = ctx.screen_rect();
        let max_w = (screen.width() - 16.0).max(240.0);
        let max_h = (screen.height() - 16.0).max(240.0);
        let def_w = 400.0f32.min(max_w);
        let def_h = 620.0f32.min(max_h);
        let min_w = 280.0f32.min(max_w);
        let min_h = 240.0f32.min(max_h);
        let def_x = 250.0f32
            .min((screen.max.x - def_w - 8.0).max(screen.min.x + 8.0))
            .max(screen.min.x + 8.0);
        let def_y = 20.0f32
            .min((screen.max.y - def_h - 8.0).max(screen.min.y + 8.0))
            .max(screen.min.y + 8.0);
        let inner = egui::Window::new("Sandbox Dev Panel (F1)")
            .id(egui::Id::new("sandbox_dev_panel"))
            .open(&mut open)
            .constrain_to(screen)
            .default_pos([def_x, def_y])
            .default_size([def_w, def_h])
            .min_width(min_w)
            .min_height(min_h)
            .max_size([max_w, max_h])
            .collapsible(true)
            .resizable(true)
            .show(ctx, |ui| {
                self.render_contents(ui, vctx, &mut out);
            });
        self.open = open;
        self.window_rect = if self.open && !self.docked {
            inner.map(|r| r.response.rect)
        } else {
            None
        };
        out
    }

    fn render_contents(
        &mut self,
        ui: &mut egui::Ui,
        vctx: &SandboxViewCtx<'_>,
        out: &mut SandboxOutput,
    ) {
        let mgr_rc = vctx.mgr_rc;
        let view_seat = vctx.view_seat;
        let selected_unit = vctx.selected_unit.as_ref().map(|(o, u, _)| (*o, u.clone()));
        let (all_ids, initial_hp, mut god_mode, phase) = {
            let mgr = mgr_rc.borrow();
            (
                mgr.all_player_ids(),
                mgr.params.initial_player_health,
                mgr.dev_god_mode,
                mgr.phase,
            )
        };
        let targets = self.resolve_targets(&all_ids, view_seat);

        // --- Persistent Header: Target Player + Quick Actions + Dock Toggle ---
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Target:").strong());
            if ui
                .selectable_label(self.target_mode == TargetMode::FollowViewed, "= Viewed")
                .clicked()
            {
                self.target_mode = TargetMode::FollowViewed;
            }
            for &pid in &all_ids {
                if ui
                    .selectable_label(self.target_mode == TargetMode::Player(pid), format!("P{pid}"))
                    .clicked()
                {
                    self.target_mode = TargetMode::Player(pid);
                }
            }
            if ui
                .selectable_label(self.target_mode == TargetMode::All, "All")
                .clicked()
            {
                self.target_mode = TargetMode::All;
            }
            let dock_lbl = if self.docked { "Float" } else { "Dock Left" };
            if ui.small_button(dock_lbl).clicked() {
                self.docked = !self.docked;
                self.set_status(
                    if self.docked {
                        "Docked dev panel left".into()
                    } else {
                        "Floating dev panel".into()
                    },
                    out,
                );
            }
        });

        ui.horizontal_wrapped(|ui| {
            if let [single] = targets.as_slice() {
                if *single != view_seat && ui.small_button("Scout").clicked() {
                    out.scout_seat = Some(*single);
                }
            }
            if ui.small_button("Heal Full").clicked() {
                let mut mgr = mgr_rc.borrow_mut();
                for &pid in &targets {
                    let _ = mgr.dev_set_health(pid, initial_hp);
                }
                self.set_status(format!("Healed {} to {initial_hp} HP", target_label(&targets)), out);
            }
            if ui.small_button("+50g").clicked() {
                let mgr = mgr_rc.borrow();
                for &pid in &targets {
                    mgr.get_player(pid).borrow_mut().gold += 50;
                }
                self.set_status(format!("Added +50g to {}", target_label(&targets)), out);
            }
            if ui.checkbox(&mut god_mode, "God Mode").changed() {
                mgr_rc.borrow_mut().dev_god_mode = god_mode;
                self.set_status(
                    if god_mode {
                        "God Mode ON (0 combat damage)".into()
                    } else {
                        "God Mode OFF".into()
                    },
                    out,
                );
            }
        });

        if phase != PvPGamePhase::PREPARATION {
            ui.label(
                egui::RichText::new(format!("Phase: {phase:?} (some prep edits apply on next prep)"))
                    .small()
                    .color(egui::Color32::from_rgb(230, 190, 90)),
            );
        }

        ui.separator();

        // --- Tabs ---
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, SandboxTab::Units, "Units");
            ui.selectable_value(&mut self.tab, SandboxTab::Items, "Items");
            ui.selectable_value(&mut self.tab, SandboxTab::Player, "Player");
            ui.selectable_value(&mut self.tab, SandboxTab::Combat, "Combat");
            ui.selectable_value(&mut self.tab, SandboxTab::State, "State");
        });
        ui.separator();

        match self.tab {
            SandboxTab::Units => self.render_units_tab(ui, mgr_rc, &targets, out),
            SandboxTab::Items => {
                self.render_items_tab(ui, mgr_rc, &targets, selected_unit, out)
            }
            SandboxTab::Player => self.render_player_tab(
                ui,
                mgr_rc,
                &targets,
                initial_hp,
                phase,
                vctx.combat_host,
                vctx.selected_unit.as_ref(),
                out,
            ),
            SandboxTab::Combat => self.render_combat_tab(ui, vctx, &all_ids, phase, out),
            SandboxTab::State => self.render_state_tab(ui, mgr_rc, &targets, out),
        }

        if !self.status.is_empty() {
            ui.separator();
            ui.label(
                egui::RichText::new(&self.status)
                    .small()
                    .color(egui::Color32::from_rgb(150, 220, 160)),
            );
        }
    }

    fn render_units_tab(
        &mut self,
        ui: &mut egui::Ui,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        targets: &[i32],
        out: &mut SandboxOutput,
    ) {
        let (max_star, trait_options, entries, unlocked_first) = {
            let mgr = mgr_rc.borrow();
            let gp = &mgr.params;
            let mut traits_vec: Vec<(String, String)> = gp
                .trait_definitions
                .values()
                .map(|d| (d.trait_type.as_str().to_string(), d.name.clone()))
                .collect();
            traits_vec.sort_by(|a, b| a.1.cmp(&b.1));

            let mut units_vec: Vec<(UnitType, String, String, UnitRarity, i32, Vec<String>, bool, bool)> =
                gp.units
                    .iter()
                    .map(|(ut, e)| {
                        let rar = e.rarity.unwrap_or(UnitRarity::COMMON);
                        let cost = e.cost_override.unwrap_or(rar as i32);
                        let name = if e.name.is_empty() {
                            ut.as_str().to_string()
                        } else {
                            e.name.clone()
                        };
                        let sym = if e.symbol.is_empty() {
                            ut.as_str().chars().take(3).collect()
                        } else {
                            e.symbol.clone()
                        };
                        let tkeys: Vec<String> =
                            e.traits.iter().map(|t| t.as_str().to_string()).collect();
                        let is_token = e.is_placeable_token || e.shop_order.is_none();
                        (*ut, name, sym, rar, cost, tkeys, e.unlockable, is_token)
                    })
                    .collect();
            units_vec.sort_by(|a, b| {
                a.7.cmp(&b.7)
                    .then_with(|| a.4.cmp(&b.4))
                    .then_with(|| a.1.cmp(&b.1))
            });

            let unlocked = targets
                .first()
                .map(|&pid| mgr.get_player(pid).borrow().unlocked_units.clone())
                .unwrap_or_default();
            (gp.max_star_level.max(1), traits_vec, units_vec, unlocked)
        };
        self.star_level = self.star_level.clamp(1, max_star);

        // Search + Clear
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut self.unit_search)
                    .hint_text("name, key, or symbol")
                    .desired_width(ui.available_width() - 48.0),
            );
            if ui.small_button("Clear").clicked() {
                self.unit_search.clear();
            }
        });

        // Trait dropdown + Unlockable toggle
        ui.horizontal(|ui| {
            ui.label("Trait:");
            let selected_label = match &self.trait_filter {
                None => "All Traits".to_string(),
                Some(k) => trait_options
                    .iter()
                    .find(|(tk, _)| tk == k)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| k.clone()),
            };
            egui::ComboBox::from_id_salt("sandbox_trait_filter")
                .selected_text(selected_label)
                .width(170.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.trait_filter, None, "All Traits");
                    for (tk, name) in &trait_options {
                        ui.selectable_value(&mut self.trait_filter, Some(tk.clone()), name);
                    }
                });
            ui.checkbox(&mut self.only_unlockable, "Unlockable");
        });

        // Cost filter pills
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.cost_filter, CostFilter::All, "All");
            for c in 1..=5 {
                ui.selectable_value(&mut self.cost_filter, CostFilter::Cost(c), format!("{c}g"));
            }
            ui.selectable_value(&mut self.cost_filter, CostFilter::High, "6+g");
            ui.selectable_value(&mut self.cost_filter, CostFilter::Tokens, "Tokens");
        });

        ui.separator();

        // Spawn options
        ui.horizontal_wrapped(|ui| {
            ui.label("Star:");
            for s in 1..=max_star {
                ui.selectable_value(&mut self.star_level, s, format!("{s}★"));
            }
            ui.separator();
            ui.label("Qty:");
            for q in [1, 3, 9] {
                ui.selectable_value(&mut self.spawn_count, q, format!("×{q}"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("To:");
            ui.selectable_value(&mut self.spawn_dest, SpawnDestSel::Bench, "Bench");
            ui.selectable_value(&mut self.spawn_dest, SpawnDestSel::Board, "Board");
            ui.selectable_value(&mut self.spawn_dest, SpawnDestSel::Shop, "Shop");
            if self.spawn_dest == SpawnDestSel::Board {
                ui.checkbox(&mut self.ignore_board_cap, "Ignore Cap");
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.auto_combine, "Auto-combine");
            ui.checkbox(&mut self.ignore_pool, "Ignore Pool");
            if ui.small_button("Clear Board").clicked() {
                let mut mgr = mgr_rc.borrow_mut();
                let mut total = 0;
                for &pid in targets {
                    total += mgr.dev_clear_board(pid, !self.ignore_pool);
                }
                self.set_status(
                    format!("Cleared {total} board unit(s) for {}", target_label(targets)),
                    out,
                );
            }
            if ui.small_button("Clear Bench").clicked() {
                let mut mgr = mgr_rc.borrow_mut();
                let mut total = 0;
                for &pid in targets {
                    total += mgr.dev_clear_bench(pid, !self.ignore_pool);
                }
                self.set_status(
                    format!("Cleared {total} bench unit(s) for {}", target_label(targets)),
                    out,
                );
            }
        });

        ui.separator();

        // Filtered list
        let q = self.unit_search.trim().to_lowercase();
        let filtered: Vec<_> = entries
            .iter()
            .filter(|(ut, name, sym, _, cost, tkeys, unlockable, is_token)| {
                if self.only_unlockable && !*unlockable {
                    return false;
                }
                match self.cost_filter {
                    CostFilter::All => {
                        if *is_token {
                            return false;
                        }
                    }
                    CostFilter::Cost(c) => {
                        if *is_token || *cost != c {
                            return false;
                        }
                    }
                    CostFilter::High => {
                        if *is_token || *cost < 6 {
                            return false;
                        }
                    }
                    CostFilter::Tokens => {
                        if !*is_token {
                            return false;
                        }
                    }
                }
                if let Some(tf) = &self.trait_filter {
                    if !tkeys.iter().any(|k| k == tf) {
                        return false;
                    }
                }
                if !q.is_empty()
                    && !name.to_lowercase().contains(&q)
                    && !ut.as_str().to_lowercase().contains(&q)
                    && !sym.to_lowercase().contains(&q)
                {
                    return false;
                }
                true
            })
            .collect();

        ui.label(
            egui::RichText::new(format!("{} unit(s) — click to spawn", filtered.len()))
                .small()
                .weak(),
        );

        let dest = match self.spawn_dest {
            SpawnDestSel::Bench => SpawnDest::Bench,
            SpawnDestSel::Board => SpawnDest::Board { ignore_cap: self.ignore_board_cap },
            SpawnDestSel::Shop => SpawnDest::Shop,
        };
        let opts = SpawnUnitOpts {
            star_level: self.star_level,
            count: self.spawn_count,
            dest,
            auto_combine: self.auto_combine,
            ignore_pool: self.ignore_pool,
        };

        let scroll_h = (ui.available_height() - 28.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("sandbox_units_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (ut, name, sym, rar, cost, tkeys, unlockable, is_token) in filtered {
                    ui.horizontal(|ui| {
                        let col = if *is_token {
                            egui::Color32::from_rgb(130, 130, 145)
                        } else {
                            rarity_color(*rar)
                        };
                        let lock_tag = if *unlockable && !unlocked_first.contains(ut) {
                            " [L]"
                        } else {
                            ""
                        };
                        let label = format!("[{sym}] {name} ({cost}g){lock_tag}");
                        let btn = egui::Button::new(
                            egui::RichText::new(label).color(egui::Color32::WHITE),
                        )
                        .fill(col.gamma_multiply(0.45))
                        .min_size(egui::vec2(215.0, 22.0));
                        let resp = ui.add(btn);
                        if resp.clicked() {
                            let mut mgr = mgr_rc.borrow_mut();
                            let mut total = 0usize;
                            let mut first_err: Option<String> = None;
                            for &pid in targets {
                                match mgr.dev_spawn_unit(pid, *ut, opts) {
                                    Ok(n) => total += n,
                                    Err(e) => {
                                        if first_err.is_none() {
                                            first_err = Some(e);
                                        }
                                    }
                                }
                            }
                            if total > 0 {
                                self.set_status(
                                    format!(
                                        "Spawned {total}× {}★ {name} for {}",
                                        opts.star_level,
                                        target_label(targets)
                                    ),
                                    out,
                                );
                            } else if let Some(e) = first_err {
                                self.set_status(format!("Spawn failed: {e}"), out);
                            }
                        }
                        if !tkeys.is_empty() {
                            let t_text = tkeys.join(", ");
                            ui.add(
                                egui::Label::new(egui::RichText::new(t_text).small().weak())
                                    .truncate(),
                            );
                        }
                    });
                }
            });
    }

    fn render_items_tab(
        &mut self,
        ui: &mut egui::Ui,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        targets: &[i32],
        selected_unit: Option<(i32, UnitRef)>,
        out: &mut SandboxOutput,
    ) {
        let items: Vec<(ItemType, String, String, String, ItemCategory)> = {
            let mgr = mgr_rc.borrow();
            let mut v: Vec<_> = mgr
                .params
                .item_definitions
                .values()
                .map(|d| {
                    let cat = if d.grants_trait.is_some() {
                        ItemCategory::Emblems
                    } else if d.is_consumable {
                        ItemCategory::Consumables
                    } else if d.is_special || d.shop_rarity.is_some() {
                        ItemCategory::Special
                    } else if d.is_combined {
                        ItemCategory::Combined
                    } else {
                        ItemCategory::Components
                    };
                    (
                        d.item_type,
                        d.name.clone(),
                        d.symbol.clone(),
                        d.description.clone(),
                        cat,
                    )
                })
                .collect();
            v.sort_by(|a, b| a.1.cmp(&b.1));
            v
        };

        // Search
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut self.item_search)
                    .hint_text("name, key, symbol, or text")
                    .desired_width(ui.available_width() - 48.0),
            );
            if ui.small_button("Clear").clicked() {
                self.item_search.clear();
            }
        });

        // Category filter
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.item_category, ItemCategory::All, "All");
            ui.selectable_value(&mut self.item_category, ItemCategory::Components, "Comp");
            ui.selectable_value(&mut self.item_category, ItemCategory::Combined, "Combined");
            ui.selectable_value(&mut self.item_category, ItemCategory::Emblems, "Emblems");
            ui.selectable_value(&mut self.item_category, ItemCategory::Consumables, "Selectors");
            ui.selectable_value(&mut self.item_category, ItemCategory::Special, "Special");
        });

        // Equip toggle + helpers
        let matching_selected = selected_unit
            .as_ref()
            .filter(|(owner, _)| targets.contains(owner))
            .cloned();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.equip_on_selected, "Equip on selected");
            if ui.small_button("Clear Inv").clicked() {
                let mut mgr = mgr_rc.borrow_mut();
                let mut total = 0;
                for &pid in targets {
                    total += mgr.dev_clear_inventory(pid);
                }
                self.set_status(
                    format!("Cleared {total} item(s) for {}", target_label(targets)),
                    out,
                );
            }
            if let Some((owner, ref u)) = matching_selected {
                let eq_count = u.borrow().equipped_items.len();
                if eq_count > 0 && ui.small_button(format!("Unequip All ({eq_count})")).clicked() {
                    let n = mgr_rc.borrow_mut().dev_unequip_all(owner, u);
                    self.set_status(format!("Unequipped {n} item(s) on P{owner}"), out);
                }
            }
        });
        if self.equip_on_selected {
            match &matching_selected {
                Some((owner, u)) => {
                    let uname = u.borrow().unit_type.as_str().to_string();
                    ui.label(
                        egui::RichText::new(format!("Target unit: P{owner} {uname}"))
                            .small()
                            .color(egui::Color32::from_rgb(130, 200, 255)),
                    );
                }
                None => {
                    ui.label(
                        egui::RichText::new("Select a unit belonging to the target player to equip directly.")
                            .small()
                            .color(egui::Color32::from_rgb(230, 190, 90)),
                    );
                }
            }
        }

        ui.separator();

        let q = self.item_search.trim().to_lowercase();
        let filtered: Vec<_> = items
            .iter()
            .filter(|(it, name, sym, desc, cat)| {
                if self.item_category != ItemCategory::All && *cat != self.item_category {
                    return false;
                }
                if !q.is_empty()
                    && !name.to_lowercase().contains(&q)
                    && !it.as_str().to_lowercase().contains(&q)
                    && !sym.to_lowercase().contains(&q)
                    && !desc.to_lowercase().contains(&q)
                {
                    return false;
                }
                true
            })
            .collect();

        ui.label(
            egui::RichText::new(format!("{} item(s) — click to grant", filtered.len()))
                .small()
                .weak(),
        );

        let scroll_h = (ui.available_height() - 28.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("sandbox_items_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (it, name, sym, desc, cat) in filtered {
                    let tag = match cat {
                        ItemCategory::Components => "comp",
                        ItemCategory::Combined => "comb",
                        ItemCategory::Emblems => "emb",
                        ItemCategory::Consumables => "sel",
                        ItemCategory::Special => "spec",
                        ItemCategory::All => "",
                    };
                    let btn = egui::Button::new(format!("[{sym}] {name}  ({tag})"))
                        .min_size(egui::vec2(ui.available_width() - 8.0, 22.0));
                    let resp = ui.add(btn);
                    if !desc.is_empty() {
                        resp.clone().on_hover_text(desc);
                    }
                    if resp.clicked() {
                        let mut mgr = mgr_rc.borrow_mut();
                        if self.equip_on_selected {
                            if let Some((owner, ref u)) = matching_selected {
                                match mgr.dev_grant_item(owner, *it, Some(u)) {
                                    Ok(msg) => self.set_status(msg, out),
                                    Err(e) => self.set_status(format!("Equip failed: {e}"), out),
                                }
                            } else {
                                self.set_status("No matching selected unit to equip onto".into(), out);
                            }
                        } else {
                            let mut ok_count = 0;
                            for &pid in targets {
                                if mgr.dev_grant_item(pid, *it, None).is_ok() {
                                    ok_count += 1;
                                }
                            }
                            self.set_status(
                                format!("Granted {name} to {ok_count} player(s)"),
                                out,
                            );
                        }
                    }
                }
            });
    }

    fn render_player_tab(
        &mut self,
        ui: &mut egui::Ui,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        targets: &[i32],
        initial_hp: i32,
        phase: PvPGamePhase,
        combat_host: Option<i32>,
        selected_unit: Option<&(i32, UnitRef, String)>,
        out: &mut SandboxOutput,
    ) {
        let Some(&first_pid) = targets.first() else {
            ui.label("No players available.");
            return;
        };
        let (mut hp, alive, mut gold, level, eff_max_lv, base_max_lv, bonus_max_lv, used_slots, mut max_board, mut win_s, mut loss_s, locked) = {
            let mgr = mgr_rc.borrow();
            let p = mgr.get_player(first_pid);
            let pb = p.borrow();
            (
                pb.health,
                mgr.is_player_alive(first_pid),
                pb.gold,
                pb.level,
                pb.effective_max_level(),
                mgr.params.max_level(),
                pb.bonus_max_level,
                pb.used_board_slots(),
                pb.max_units_on_board,
                pb.win_streak,
                pb.loss_streak,
                mgr.is_shop_locked(first_pid),
            )
        };

        let multi_note = if targets.len() > 1 {
            format!("Editing {} (showing P{first_pid}'s values)", target_label(targets))
        } else {
            format!("Player {first_pid} ({})", if alive { "Alive" } else { "Eliminated" })
        };
        let scroll_h = (ui.available_height() - 24.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("sandbox_player_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
        ui.label(egui::RichText::new(multi_note).strong());
        ui.add_space(4.0);

        // Health
        ui.group(|ui| {
            ui.label(egui::RichText::new("Health").strong());
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut hp).range(0..=999)).changed() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_set_health(pid, hp);
                    }
                }
                for (lbl, delta) in [("−10", -10), ("−1", -1), ("+10", 10)] {
                    if ui.small_button(lbl).clicked() {
                        let mut mgr = mgr_rc.borrow_mut();
                        for &pid in targets {
                            let cur = mgr.get_player(pid).borrow().health;
                            let _ = mgr.dev_set_health(pid, cur + delta);
                        }
                    }
                }
                if ui.small_button("1 HP").clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_set_health(pid, 1);
                    }
                }
                if ui.small_button(format!("Full ({initial_hp})")).clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_set_health(pid, initial_hp);
                    }
                    self.set_status(format!("Restored {} to {initial_hp} HP", target_label(targets)), out);
                }
            });
            if !alive {
                if ui.button("Revive Player (100 HP)").clicked() {
                    let _ = mgr_rc.borrow_mut().dev_set_health(first_pid, initial_hp);
                    self.set_status(format!("Revived P{first_pid} ({initial_hp} HP)"), out);
                }
            }
        });

        // Gold
        ui.group(|ui| {
            ui.label(egui::RichText::new("Gold").strong());
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut gold).range(0..=99999)).changed() {
                    let mgr = mgr_rc.borrow();
                    for &pid in targets {
                        mgr.get_player(pid).borrow_mut().gold = gold;
                    }
                }
                for (lbl, delta) in [("+10", 10), ("+50", 50), ("+500", 500)] {
                    if ui.small_button(lbl).clicked() {
                        let mgr = mgr_rc.borrow();
                        for &pid in targets {
                            mgr.get_player(pid).borrow_mut().gold += delta;
                        }
                    }
                }
                if ui.small_button("0").clicked() {
                    let mgr = mgr_rc.borrow();
                    for &pid in targets {
                        mgr.get_player(pid).borrow_mut().gold = 0;
                    }
                }
            });
        });

        // Level & XP
        ui.group(|ui| {
            ui.label(egui::RichText::new(format!("Level: {level} / {eff_max_lv}")).strong());
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("−1 Lv").clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let cur = mgr.get_player(pid).borrow().level;
                        let _ = mgr.dev_set_level(pid, cur - 1);
                    }
                }
                if ui.small_button("+1 Lv").clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let cur = mgr.get_player(pid).borrow().level;
                        let _ = mgr.dev_set_level(pid, cur + 1);
                    }
                }
                if ui.small_button("+4 XP").clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        mgr.get_player(pid).borrow_mut().gain_experience(4);
                        mgr.dev_reconcile_player(pid);
                    }
                }
                if ui.small_button("Max Lv").clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let cap = mgr.get_player(pid).borrow().effective_max_level();
                        let _ = mgr.dev_set_level(pid, cap);
                    }
                }
                let mut extra_lv = bonus_max_lv >= 1;
                if ui
                    .checkbox(&mut extra_lv, format!("Max Lv {}", base_max_lv + 1))
                    .changed()
                {
                    let mgr = mgr_rc.borrow();
                    for &pid in targets {
                        mgr.get_player(pid).borrow_mut().bonus_max_level = if extra_lv { 1 } else { 0 };
                    }
                }
            });
        });

        // Streaks & Board Cap
        ui.group(|ui| {
            ui.label(egui::RichText::new("Streaks & Board Cap").strong());
            ui.horizontal(|ui| {
                ui.label("Win:");
                if ui.add(egui::DragValue::new(&mut win_s).range(0..=50)).changed() {
                    let new_loss = if win_s > 0 { 0 } else { loss_s };
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_set_streaks(pid, win_s, new_loss);
                    }
                }
                ui.label("Loss:");
                if ui.add(egui::DragValue::new(&mut loss_s).range(0..=50)).changed() {
                    let new_win = if loss_s > 0 { 0 } else { win_s };
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_set_streaks(pid, new_win, loss_s);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(format!("Board slots: {used_slots} /"));
                if ui.add(egui::DragValue::new(&mut max_board).range(0..=28)).changed() {
                    let mgr = mgr_rc.borrow();
                    for &pid in targets {
                        mgr.get_player(pid).borrow_mut().max_units_on_board = max_board;
                    }
                }
            });
        });

        // Shop
        ui.group(|ui| {
            ui.label(egui::RichText::new("Shop").strong());
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Free Reroll").clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_free_reroll(pid, self.count_free_reroll);
                    }
                    self.set_status(format!("Rerolled shop for {}", target_label(targets)), out);
                }
                ui.checkbox(&mut self.count_free_reroll, "Count reroll");
                let lock_lbl = if locked { "Unlock Shop" } else { "Lock Shop" };
                if ui.small_button(lock_lbl).clicked() {
                    let mut mgr = mgr_rc.borrow_mut();
                    for &pid in targets {
                        let _ = mgr.dev_toggle_shop_lock(pid);
                    }
                }
            });
        });

        // Selected Unit Editor (prep + combat actions)
        if let Some((owner, unit, slot_label)) = selected_unit {
            ui.add_space(4.0);
            self.render_selected_unit_editor(ui, mgr_rc, *owner, unit, slot_label, phase, combat_host, out);
        }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_selected_unit_editor(
        &mut self,
        ui: &mut egui::Ui,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        owner: i32,
        unit: &UnitRef,
        slot_label: &str,
        phase: PvPGamePhase,
        combat_host: Option<i32>,
        out: &mut SandboxOutput,
    ) {
        let (max_star, trait_options) = {
            let mgr = mgr_rc.borrow();
            let mut tv: Vec<(String, String)> = mgr
                .params
                .trait_definitions
                .values()
                .map(|d| (d.trait_type.as_str().to_string(), d.name.clone()))
                .collect();
            tv.sort_by(|a, b| a.1.cmp(&b.1));
            (mgr.params.max_star_level.max(1), tv)
        };
        let (ut, star, hp, max_hp, mana, max_mana, hex_tag, bonus_traits, eq_count) = {
            let b = unit.borrow();
            (
                b.unit_type,
                b.level,
                b.current_health,
                b.get_max_health().max(1.0),
                b.current_mana,
                b.get_max_mana().max(1.0),
                b.active_hex_tag.clone(),
                b.bonus_traits.clone(),
                b.equipped_items.len(),
            )
        };
        let disp_name = {
            let mgr = mgr_rc.borrow();
            mgr.params
                .units
                .get(&ut)
                .map(|e| {
                    if e.name.is_empty() {
                        ut.as_str().to_string()
                    } else {
                        e.name.clone()
                    }
                })
                .unwrap_or_else(|| ut.as_str().to_string())
        };

        ui.group(|ui| {
            ui.label(egui::RichText::new("Selected Unit Editor").strong());
            ui.label(
                egui::RichText::new(format!(
                    "{disp_name} — P{owner} • {star}★ • {slot_label}"
                ))
                .color(egui::Color32::from_rgb(150, 210, 255)),
            );
            if let Some(tag) = hex_tag {
                ui.label(egui::RichText::new(format!("Hex tag: {tag}")).small().weak());
            }
            if phase == PvPGamePhase::COMBAT {
                ui.label(
                    egui::RichText::new(format!(
                        "HP: {:.0}/{:.0}  Mana: {:.0}/{:.0}",
                        hp, max_hp, mana, max_mana
                    ))
                    .small(),
                );
                if let Some(host_id) = combat_host {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("HP %:");
                        for (lbl, pct) in [("1%", 0.01), ("25%", 0.25), ("50%", 0.5), ("100%", 1.0)] {
                            if ui.small_button(lbl).clicked() {
                                match mgr_rc.borrow_mut().dev_set_combat_unit_hp_pct(host_id, unit, pct) {
                                    Ok(nhp) => self.set_status(format!("Set {disp_name} HP to {nhp:.0}"), out),
                                    Err(e) => self.set_status(format!("HP edit failed: {e}"), out),
                                }
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Fill Mana").clicked() {
                            match mgr_rc.borrow_mut().dev_set_combat_unit_mana(host_id, unit, true) {
                                Ok(m) => self.set_status(format!("Filled {disp_name} mana ({m:.0})"), out),
                                Err(e) => self.set_status(format!("Mana edit failed: {e}"), out),
                            }
                        }
                        if ui.small_button("Zero Mana").clicked() {
                            match mgr_rc.borrow_mut().dev_set_combat_unit_mana(host_id, unit, false) {
                                Ok(_) => self.set_status(format!("Zeroed {disp_name} mana"), out),
                                Err(e) => self.set_status(format!("Mana edit failed: {e}"), out),
                            }
                        }
                        if ui.small_button("Kill Unit").clicked() {
                            match mgr_rc.borrow_mut().dev_kill_combat_unit(host_id, unit) {
                                Ok(()) => self.set_status(format!("Killed {disp_name}"), out),
                                Err(e) => self.set_status(format!("Kill failed: {e}"), out),
                            }
                        }
                        if ui.small_button("Full Heal & Cleanse").clicked() {
                            match mgr_rc.borrow_mut().dev_heal_and_cleanse_combat_unit(host_id, unit) {
                                Ok(n) => self.set_status(
                                    format!("Healed {disp_name} (cleared {n} debuff(s))"),
                                    out,
                                ),
                                Err(e) => self.set_status(format!("Cleanse failed: {e}"), out),
                            }
                        }
                    });
                } else {
                    ui.label(egui::RichText::new("No active combat engine for selection.").small().weak());
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Star:");
                    for s in 1..=max_star {
                        if ui.selectable_label(star == s, format!("{s}★")).clicked() {
                            match mgr_rc.borrow_mut().dev_set_unit_star(owner, unit, s) {
                                Ok(ns) => self.set_status(format!("Set {disp_name} to {ns}★"), out),
                                Err(e) => self.set_status(format!("Star edit failed: {e}"), out),
                            }
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Clone Unit").clicked() {
                        match mgr_rc
                            .borrow_mut()
                            .dev_clone_unit(owner, unit, SpawnDest::Bench)
                        {
                            Ok(_) => self.set_status(format!("Cloned {disp_name} to P{owner} bench"), out),
                            Err(e) => self.set_status(format!("Clone failed: {e}"), out),
                        }
                    }
                    if ui.small_button("Delete Unit").clicked() {
                        match mgr_rc
                            .borrow_mut()
                            .dev_delete_unit(owner, unit, !self.ignore_pool)
                        {
                            Ok(true) => {
                                out.clear_selection = true;
                                self.set_status(format!("Deleted {disp_name} from P{owner}"), out);
                            }
                            Ok(false) => self.set_status("Unit not found on player board/bench".into(), out),
                            Err(e) => self.set_status(format!("Delete failed: {e}"), out),
                        }
                    }
                    if eq_count > 0 && ui.small_button(format!("Unequip All ({eq_count})")).clicked() {
                        let n = mgr_rc.borrow_mut().dev_unequip_all(owner, unit);
                        self.set_status(format!("Unequipped {n} item(s) on P{owner}"), out);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let sel_lbl = self
                        .bonus_trait_pick
                        .as_deref()
                        .and_then(|k| trait_options.iter().find(|(tk, _)| tk == k).map(|(_, n)| n.clone()))
                        .unwrap_or_else(|| "Select Trait".into());
                    egui::ComboBox::from_id_salt("sandbox_bonus_trait_pick")
                        .selected_text(sel_lbl)
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            for (tk, name) in &trait_options {
                                ui.selectable_value(&mut self.bonus_trait_pick, Some(tk.clone()), name);
                            }
                        });
                    if ui.small_button("Toggle Bonus Trait").clicked() {
                        if let Some(ref tk) = self.bonus_trait_pick {
                            let tt = TraitType::new(tk);
                            match mgr_rc.borrow_mut().dev_toggle_bonus_trait(owner, unit, tt) {
                                Ok(added) => self.set_status(
                                    format!(
                                        "{} bonus trait {tk} on {disp_name}",
                                        if added { "Added" } else { "Removed" }
                                    ),
                                    out,
                                ),
                                Err(e) => self.set_status(format!("Trait toggle failed: {e}"), out),
                            }
                        }
                    }
                });
                if !bonus_traits.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Bonus:").small().weak());
                        for bt in bonus_traits {
                            if ui
                                .small_button(format!("{} ×", bt.as_str()))
                                .clicked()
                            {
                                let _ = mgr_rc.borrow_mut().dev_toggle_bonus_trait(owner, unit, bt);
                                self.set_status(format!("Removed bonus trait {}", bt.as_str()), out);
                            }
                        }
                    });
                }
            }
        });
    }

    fn render_combat_tab(
        &mut self,
        ui: &mut egui::Ui,
        vctx: &SandboxViewCtx<'_>,
        all_ids: &[i32],
        phase: PvPGamePhase,
        out: &mut SandboxOutput,
    ) {
        let mgr_rc = vctx.mgr_rc;
        let (round, max_rounds, forced_pairing) = {
            let mgr = mgr_rc.borrow();
            (
                mgr.current_round,
                mgr.params.max_rounds.max(1),
                mgr.dev_forced_pairing,
            )
        };
        if !all_ids.contains(&self.pair_p1) {
            if let Some(&first) = all_ids.first() {
                self.pair_p1 = first;
            }
        }
        if !all_ids.contains(&self.pair_p2) || self.pair_p2 == self.pair_p1 {
            if let Some(&other) = all_ids.iter().find(|&&id| id != self.pair_p1) {
                self.pair_p2 = other;
            }
        }
        self.jump_round = self.jump_round.clamp(1, max_rounds);

        let scroll_h = (ui.available_height() - 24.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("sandbox_combat_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Combat Playback
                ui.group(|ui| {
                    ui.label(egui::RichText::new("Combat Playback").strong());
                    let in_combat = phase == PvPGamePhase::COMBAT;
                    let half_sec_frames = (vctx.base_fps * 0.5).round().max(1.0) as usize;
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(in_combat && vctx.paused, egui::Button::new("Step +1 Frame"))
                            .clicked()
                        {
                            out.step_frames = 1;
                        }
                        if ui
                            .add_enabled(in_combat && vctx.paused, egui::Button::new("Step +0.5s"))
                            .clicked()
                        {
                            out.step_frames = half_sec_frames;
                        }
                        if ui
                            .add_enabled(in_combat, egui::Button::new("Instant-Resolve"))
                            .clicked()
                        {
                            out.instant_resolve = true;
                        }
                        if ui
                            .add_enabled(
                                in_combat || phase == PvPGamePhase::CAROUSEL,
                                egui::Button::new("Abort Combat"),
                            )
                            .clicked()
                        {
                            out.abort_combat = true;
                        }
                    });
                    if in_combat && !vctx.paused {
                        ui.label(
                            egui::RichText::new("Pause combat to use frame stepping.")
                                .small()
                                .weak(),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Speed:");
                        let cur_mult = if vctx.base_fps > 0.0 {
                            vctx.current_fps / vctx.base_fps
                        } else {
                            1.0
                        };
                        for (lbl, mult) in [
                            ("0.25×", 0.25),
                            ("0.5×", 0.5),
                            ("1×", 1.0),
                            ("2×", 2.0),
                            ("4×", 4.0),
                            ("8×", 8.0),
                        ] {
                            let active = (cur_mult - mult).abs() < 0.05;
                            if ui.selectable_label(active, lbl).clicked() {
                                out.set_speed_mult = Some(mult);
                            }
                        }
                    });
                });

                // Match Flow
                ui.group(|ui| {
                    ui.label(egui::RichText::new(format!("Match Flow (Round {round}/{max_rounds})")).strong());
                    let mut freeze = vctx.freeze_bots;
                    if ui.checkbox(&mut freeze, "Freeze AI (skip bot actions in prep)").changed() {
                        out.set_freeze_bots = Some(freeze);
                        self.set_status(
                            if freeze { "AI frozen".into() } else { "AI resumed".into() },
                            out,
                        );
                    }
                    if ui
                        .checkbox(&mut self.edit_any_seat, "Edit Any Seat (prep)")
                        .changed()
                    {
                        self.set_status(
                            if self.edit_any_seat {
                                "Edit Any Seat ON (prep actions route to viewed seat)".into()
                            } else {
                                "Edit Any Seat OFF".into()
                            },
                            out,
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                phase == PvPGamePhase::PREPARATION,
                                egui::Button::new("Start Combat Now"),
                            )
                            .clicked()
                        {
                            out.start_combat = true;
                        }
                        if ui.small_button("Restart Match").clicked() {
                            out.restart_match = true;
                        }
                        if ui.small_button("Back to Setup").clicked() {
                            out.back_to_setup = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Jump to Round:");
                        ui.add(egui::DragValue::new(&mut self.jump_round).range(1..=max_rounds));
                        if ui.small_button("Jump").clicked() {
                            let nr = mgr_rc.borrow_mut().dev_set_round(self.jump_round);
                            self.set_status(format!("Jumped to round {nr}"), out);
                        }
                    });
                });

                // Force Next Pairing
                ui.group(|ui| {
                    ui.label(egui::RichText::new("Force Next Pairing").strong());
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("sandbox_pair_p1")
                            .selected_text(format!("P{}", self.pair_p1))
                            .width(64.0)
                            .show_ui(ui, |ui| {
                                for &pid in all_ids {
                                    ui.selectable_value(&mut self.pair_p1, pid, format!("P{pid}"));
                                }
                            });
                        ui.label("vs");
                        egui::ComboBox::from_id_salt("sandbox_pair_p2")
                            .selected_text(format!("P{}", self.pair_p2))
                            .width(64.0)
                            .show_ui(ui, |ui| {
                                for &pid in all_ids {
                                    ui.selectable_value(&mut self.pair_p2, pid, format!("P{pid}"));
                                }
                            });
                        ui.selectable_value(&mut self.pair_ghost, false, "PvP");
                        ui.selectable_value(&mut self.pair_ghost, true, "Ghost");
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Set Forced Pairing").clicked() {
                            match mgr_rc.borrow_mut().dev_set_forced_pairing(Some((
                                self.pair_p1,
                                self.pair_p2,
                                self.pair_ghost,
                            ))) {
                                Ok(()) => self.set_status(
                                    format!(
                                        "Forced next pairing: P{} vs P{} ({})",
                                        self.pair_p1,
                                        self.pair_p2,
                                        if self.pair_ghost { "Ghost" } else { "PvP" }
                                    ),
                                    out,
                                ),
                                Err(e) => self.set_status(format!("Pairing failed: {e}"), out),
                            }
                        }
                        if forced_pairing.is_some() && ui.small_button("Clear").clicked() {
                            let _ = mgr_rc.borrow_mut().dev_set_forced_pairing(None);
                            self.set_status("Cleared forced pairing".into(), out);
                        }
                    });
                    if let Some((a, b, ghost)) = forced_pairing {
                        ui.label(
                            egui::RichText::new(format!(
                                "Active: P{a} vs P{b} ({})",
                                if ghost { "Ghost" } else { "PvP" }
                            ))
                            .small()
                            .color(egui::Color32::from_rgb(230, 190, 90)),
                        );
                    }
                });

                // Snapshots
                ui.group(|ui| {
                    ui.label(egui::RichText::new("Snapshots (fork)").strong());
                    let can_save = matches!(phase, PvPGamePhase::PREPARATION | PvPGamePhase::GAME_OVER);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(can_save, egui::Button::new("Save Snapshot"))
                            .clicked()
                        {
                            out.save_snapshot = true;
                        }
                        if ui
                            .add_enabled(self.snapshot.is_some(), egui::Button::new("Load Snapshot"))
                            .clicked()
                        {
                            out.load_snapshot = true;
                        }
                    });
                    if let Some((sr, np)) = self.snapshot_meta {
                        ui.label(
                            egui::RichText::new(format!("Saved: Round {sr} ({np} players)"))
                                .small()
                                .weak(),
                        );
                    } else if !can_save {
                        ui.label(
                            egui::RichText::new("Save Snapshot is available in PREPARATION or GAME_OVER.")
                                .small()
                                .weak(),
                        );
                    }
                });
            });
    }

    fn render_state_tab(
        &mut self,
        ui: &mut egui::Ui,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        targets: &[i32],
        out: &mut SandboxOutput,
    ) {
        let Some(&first_pid) = targets.first() else {
            ui.label("No players available.");
            return;
        };
        let (mut enforce_unlocks, counters, flags, unlocked_count, unlockable_total, overlays, board_size) = {
            let mgr = mgr_rc.borrow();
            let p = mgr.get_player(first_pid);
            let pb = p.borrow();
            let cs: Vec<(String, f64)> = pb
                .trait_counters
                .iter()
                .map(|(k, &v)| (k.clone(), v))
                .collect();
            let fs: Vec<String> = pb.flags.iter().cloned().collect();
            let ov: Vec<((i32, i32), String)> = pb
                .hex_overlays
                .iter()
                .map(|(&pos, t)| (pos, t.clone()))
                .collect();
            let total_u = mgr.params.units.values().filter(|e| e.unlockable).count();
            let bsize = mgr.get_board(first_pid).borrow().size;
            (
                mgr.params.enforce_unit_unlocks,
                cs,
                fs,
                pb.unlocked_units.len(),
                total_u,
                ov,
                bsize,
            )
        };

        let scroll_h = (ui.available_height() - 24.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("sandbox_state_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("Inspecting P{first_pid}")).strong());
                    if ui.small_button("Reconcile Target(s)").clicked() {
                        let mut mgr = mgr_rc.borrow_mut();
                        for &pid in targets {
                            mgr.dev_reconcile_player(pid);
                        }
                        self.set_status(format!("Reconciled {}", target_label(targets)), out);
                    }
                    if ui.small_button("Reconcile All").clicked() {
                        mgr_rc.borrow_mut().dev_reconcile_all();
                        self.set_status("Reconciled all players".into(), out);
                    }
                });

                // trait_counters
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("trait_counters").strong());
                        if ui.small_button("Evaluate Reward Tracks").clicked() {
                            let mut mgr = mgr_rc.borrow_mut();
                            for &pid in targets {
                                mgr.evaluate_reward_tracks(pid);
                            }
                            self.set_status(
                                format!("Evaluated reward tracks for {}", target_label(targets)),
                                out,
                            );
                        }
                    });
                    for (k, mut v) in counters {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&k).small()).truncate());
                            if ui.add(egui::DragValue::new(&mut v).speed(0.5)).changed() {
                                let _ = mgr_rc.borrow_mut().dev_set_trait_counter(first_pid, &k, v);
                            }
                            if ui.small_button("×").clicked() {
                                let _ = mgr_rc.borrow_mut().dev_remove_trait_counter(first_pid, &k);
                                self.set_status(format!("Removed counter '{k}'"), out);
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_counter_key)
                                .hint_text("counter key")
                                .desired_width(120.0),
                        );
                        ui.add(egui::DragValue::new(&mut self.new_counter_val).speed(0.5));
                        if ui.small_button("+ Add Counter").clicked() {
                            match mgr_rc.borrow_mut().dev_set_trait_counter(
                                first_pid,
                                &self.new_counter_key,
                                self.new_counter_val,
                            ) {
                                Ok(()) => {
                                    let k = self.new_counter_key.trim().to_string();
                                    self.new_counter_key.clear();
                                    self.set_status(format!("Set counter '{k}'"), out);
                                }
                                Err(e) => self.set_status(e, out),
                            }
                        }
                    });
                });

                // flags
                ui.group(|ui| {
                    ui.label(egui::RichText::new("flags").strong());
                    for f in flags {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&f).small()).truncate());
                            if ui.small_button("×").clicked() {
                                let _ = mgr_rc.borrow_mut().dev_set_flag(first_pid, &f, false);
                                self.set_status(format!("Removed flag '{f}'"), out);
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_flag)
                                .hint_text("flag key")
                                .desired_width(150.0),
                        );
                        if ui.small_button("+ Add Flag").clicked() {
                            match mgr_rc.borrow_mut().dev_set_flag(first_pid, &self.new_flag, true) {
                                Ok(()) => {
                                    let f = self.new_flag.trim().to_string();
                                    self.new_flag.clear();
                                    self.set_status(format!("Added flag '{f}'"), out);
                                }
                                Err(e) => self.set_status(e, out),
                            }
                        }
                    });
                });

                // unlocked_units
                ui.group(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "unlocked_units ({unlocked_count}/{unlockable_total})"
                        ))
                        .strong(),
                    );
                    if ui
                        .checkbox(&mut enforce_unlocks, "Enforce Unit Unlocks (live)")
                        .changed()
                    {
                        mgr_rc.borrow_mut().dev_set_enforce_unit_unlocks(enforce_unlocks);
                        self.set_status(
                            format!("enforce_unit_unlocks = {enforce_unlocks}"),
                            out,
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Unlock All").clicked() {
                            let mut mgr = mgr_rc.borrow_mut();
                            for &pid in targets {
                                let _ = mgr.dev_unlock_all_units(pid);
                            }
                            self.set_status(
                                format!("Unlocked all units for {}", target_label(targets)),
                                out,
                            );
                        }
                        if ui.small_button("Lock All").clicked() {
                            let mut mgr = mgr_rc.borrow_mut();
                            for &pid in targets {
                                let _ = mgr.dev_lock_all_units(pid);
                            }
                            self.set_status(
                                format!("Locked all units for {}", target_label(targets)),
                                out,
                            );
                        }
                        if ui.small_button("Eval Unlocks (Prep)").clicked() {
                            let mut mgr = mgr_rc.borrow_mut();
                            for &pid in targets {
                                mgr.evaluate_unlocks(pid, false);
                            }
                            self.set_status("Evaluated unlocks (prep)".into(), out);
                        }
                        if ui.small_button("Eval Unlocks (EoC)").clicked() {
                            let mut mgr = mgr_rc.borrow_mut();
                            for &pid in targets {
                                mgr.evaluate_unlocks(pid, true);
                            }
                            self.set_status("Evaluated unlocks (end of combat)".into(), out);
                        }
                    });
                });

                // hex_overlays
                ui.group(|ui| {
                    ui.label(egui::RichText::new("hex_overlays").strong());
                    for ((x, y), tag) in overlays {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("({x}, {y}) {tag}")).small(),
                                )
                                .truncate(),
                            );
                            if ui.small_button("×").clicked() {
                                let _ = mgr_rc
                                    .borrow_mut()
                                    .dev_remove_hex_overlay(first_pid, (x, y));
                                self.set_status(format!("Removed overlay at ({x}, {y})"), out);
                            }
                        });
                    }
                    self.new_overlay_x = self.new_overlay_x.clamp(0, (board_size.0 - 1).max(0));
                    self.new_overlay_y = self.new_overlay_y.clamp(0, (board_size.1 - 1).max(0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("x:");
                        ui.add(
                            egui::DragValue::new(&mut self.new_overlay_x)
                                .range(0..=(board_size.0 - 1).max(0)),
                        );
                        ui.label("y:");
                        ui.add(
                            egui::DragValue::new(&mut self.new_overlay_y)
                                .range(0..=(board_size.1 - 1).max(0)),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_overlay_tag)
                                .hint_text("tag")
                                .desired_width(110.0),
                        );
                        if ui.small_button("+ Add").clicked() {
                            let pos = (self.new_overlay_x, self.new_overlay_y);
                            match mgr_rc.borrow_mut().dev_set_hex_overlay(
                                first_pid,
                                pos,
                                &self.new_overlay_tag,
                            ) {
                                Ok(()) => self.set_status(
                                    format!("Added overlay '{}' at ({}, {})", self.new_overlay_tag.trim(), pos.0, pos.1),
                                    out,
                                ),
                                Err(e) => self.set_status(e, out),
                            }
                        }
                    });
                });
            });
    }
}

fn target_label(targets: &[i32]) -> String {
    if targets.len() == 1 {
        format!("P{}", targets[0])
    } else {
        format!("{} players", targets.len())
    }
}

fn rarity_color(r: UnitRarity) -> egui::Color32 {
    match r {
        UnitRarity::COMMON => egui::Color32::from_rgb(130, 140, 150),
        UnitRarity::UNCOMMON => egui::Color32::from_rgb(60, 175, 100),
        UnitRarity::RARE => egui::Color32::from_rgb(60, 140, 225),
        UnitRarity::EPIC => egui::Color32::from_rgb(175, 80, 215),
        UnitRarity::LEGENDARY => egui::Color32::from_rgb(230, 165, 40),
    }
}
