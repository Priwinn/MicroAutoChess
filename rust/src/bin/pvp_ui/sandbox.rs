//! Floating Sandbox Developer Panel for `microautochess-pvp-ui` (Phase S1).
//!
//! Renders a collapsible, resizable `egui::Window` toggled with `F1` or the
//! `Dev Panel` button when Sandbox Mode is enabled. All mutations go through
//! `PvPGameManager::dev_*` helpers in `microautochess::sandbox`.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use microautochess::items::ItemType;
use microautochess::manager::PvPGameManager;
use microautochess::sandbox::{SpawnDest, SpawnUnitOpts};
use microautochess::types::{PvPGamePhase, UnitRarity, UnitType};
use microautochess::UnitRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SandboxTab {
    Units,
    Items,
    Player,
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

/// Actions requested by the sandbox panel that `PvPUi` applies to its own state.
#[derive(Default)]
pub(crate) struct SandboxOutput {
    pub scout_seat: Option<i32>,
    pub status: Option<String>,
}

pub(crate) struct SandboxState {
    pub enabled: bool,
    pub open: bool,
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
    // Last status feedback
    status: String,
}

impl SandboxState {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            open: enabled,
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
            status: String::new(),
        }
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

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        view_seat: i32,
        selected_unit: Option<(i32, UnitRef)>,
    ) -> SandboxOutput {
        let mut out = SandboxOutput::default();
        if !self.enabled || !self.open {
            self.window_rect = None;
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
                self.render_contents(ui, mgr_rc, view_seat, selected_unit, &mut out);
            });
        self.open = open;
        self.window_rect = if self.open {
            inner.map(|r| r.response.rect)
        } else {
            None
        };
        out
    }

    fn render_contents(
        &mut self,
        ui: &mut egui::Ui,
        mgr_rc: &Rc<RefCell<PvPGameManager>>,
        view_seat: i32,
        selected_unit: Option<(i32, UnitRef)>,
        out: &mut SandboxOutput,
    ) {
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

        // --- Persistent Header: Target Player + Quick Actions ---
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
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, SandboxTab::Units, "Units");
            ui.selectable_value(&mut self.tab, SandboxTab::Items, "Items");
            ui.selectable_value(&mut self.tab, SandboxTab::Player, "Player");
        });
        ui.separator();

        match self.tab {
            SandboxTab::Units => self.render_units_tab(ui, mgr_rc, &targets, out),
            SandboxTab::Items => {
                self.render_items_tab(ui, mgr_rc, &targets, selected_unit, out)
            }
            SandboxTab::Player => self.render_player_tab(ui, mgr_rc, &targets, initial_hp, out),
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
