//! Draft-only visual editor for console group placement and card sizing.

use crate::model::{AppConfig, ButtonGroup, CONSOLE_GRID, GroupLayout};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

#[derive(Clone, Copy, PartialEq)]
enum DragKind {
    Move,
    Resize,
}

struct GroupDrag {
    group: ButtonGroup,
    original: GroupLayout,
    kind: DragKind,
}

#[derive(Default)]
pub struct LayoutEditor {
    selected: ButtonGroup,
    drag: Option<GroupDrag>,
    last_canvas: Option<Rect>,
}

impl LayoutEditor {
    /// Edit the settings draft. Saving and applying are owned by the screen header.
    pub fn show(&mut self, ui: &mut Ui, config: &mut AppConfig) {
        config.ensure_console_layout();
        ui.label("Mueve los grupos por su cabecera. Arrastra la esquina inferior derecha para cambiar su tamaño.");
        ui.label("También puedes usar los controles de posición y tamaño. Los cambios se aplican al guardar.");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (label, preset) in [
                ("Dos columnas", Preset::Columns),
                ("En filas", Preset::Rows),
                ("Invertir grupos", Preset::Swap),
                ("Restablecer diseño", Preset::Reset),
            ] {
                if ui
                    .add_sized([125.0, 34.0], egui::Button::new(label))
                    .clicked()
                {
                    apply_preset(config, preset);
                    self.drag = None;
                }
            }
        });
        // Reserve identical space for valid/error states, so discovering an
        // overlap during dragging cannot move or rescale the preview canvas.
        let (validation_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
        let (validation, color) = match config.validate_layout() {
            Ok(()) => (
                "Los grupos están dentro del área disponible y no se superponen.".to_owned(),
                Color32::LIGHT_GRAY,
            ),
            Err(error) => (
                format!("Diseño pendiente de corregir: {error}"),
                Color32::from_rgb(255, 128, 128),
            ),
        };
        let painter = ui
            .painter()
            .with_clip_rect(validation_rect.intersect(ui.clip_rect()));
        let text = painter.layout(
            validation,
            FontId::proportional(13.0),
            color,
            validation_rect.width(),
        );
        painter.galley(validation_rect.min, text, color);
        ui.separator();
        let height = ui.available_height().clamp(270.0, 620.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(270.0, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(270.0);
                    egui::ScrollArea::vertical()
                        .id_salt("layout_properties")
                        .max_height(height)
                        .show(ui, |ui| self.properties(ui, config));
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.heading("Vista previa");
                let width = ui.available_width().max(240.0);
                let canvas_height = (height - 78.0).max(190.0);
                let (canvas, _) =
                    ui.allocate_exact_size(Vec2::new(width, canvas_height), Sense::hover());
                self.preview(ui, canvas, config);
                ui.add_space(5.0);
                let (locked, _) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::hover());
                let painter = ui
                    .painter()
                    .with_clip_rect(locked.intersect(ui.clip_rect()));
                painter.rect_filled(locked, 5, Color32::from_rgb(70, 34, 39));
                painter.text(
                    locked.center(),
                    Align2::CENTER_CENTER,
                    "PTT y corte permanecen fijos",
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
            });
        });
    }

    fn properties(&mut self, ui: &mut Ui, config: &mut AppConfig) {
        ui.heading("Grupo seleccionado");
        for layout in &config.console_layout {
            if ui
                .add_sized(
                    [245.0, 36.0],
                    egui::Button::new(layout.title()).selected(self.selected == layout.group),
                )
                .clicked()
            {
                self.selected = layout.group;
                self.drag = None;
            }
        }
        ui.separator();
        let Some(layout) = config
            .console_layout
            .iter_mut()
            .find(|layout| layout.group == self.selected)
        else {
            return;
        };
        // Keep numeric controls useful even if a manually edited JSON was invalid.
        layout.columns = layout.columns.clamp(3, CONSOLE_GRID);
        layout.rows = layout.rows.clamp(3, CONSOLE_GRID);
        layout.column = layout.column.min(CONSOLE_GRID - layout.columns);
        layout.row = layout.row.min(CONSOLE_GRID - layout.rows);
        ui.label("Posición en la cuadrícula de 12 x 12");
        egui::Grid::new("layout_position")
            .num_columns(2)
            .spacing([12.0, 12.0])
            .show(ui, |ui| {
                ui.label("Columna (desde 0)");
                ui.add(
                    egui::DragValue::new(&mut layout.column)
                        .range(0..=CONSOLE_GRID - layout.columns)
                        .speed(0.1),
                );
                ui.end_row();
                ui.label("Fila (desde 0)");
                ui.add(
                    egui::DragValue::new(&mut layout.row)
                        .range(0..=CONSOLE_GRID - layout.rows)
                        .speed(0.1),
                );
                ui.end_row();
                ui.label("Ancho del grupo");
                ui.add(
                    egui::DragValue::new(&mut layout.columns)
                        .range(3..=CONSOLE_GRID)
                        .speed(0.1)
                        .suffix(" columnas"),
                );
                ui.end_row();
                ui.label("Alto del grupo");
                ui.add(
                    egui::DragValue::new(&mut layout.rows)
                        .range(3..=CONSOLE_GRID)
                        .speed(0.1)
                        .suffix(" filas"),
                );
                ui.end_row();
            });
        layout.column = layout.column.min(CONSOLE_GRID - layout.columns);
        layout.row = layout.row.min(CONSOLE_GRID - layout.rows);
        ui.add_space(12.0);
        ui.heading("Tarjetas de este grupo");
        ui.label("Ancho de tarjeta");
        ui.add(egui::Slider::new(&mut layout.card_width, 140.0..=240.0).suffix(" px"));
        ui.label("Alto de tarjeta");
        ui.add(egui::Slider::new(&mut layout.card_height, 150.0..=260.0).suffix(" px"));
        ui.add_space(8.0);
        ui.label("Cada grupo conserva su tamaño de tarjeta. La consola ajusta las columnas al espacio disponible.");
        ui.label("El orden de transmisión sigue siendo el orden de selección de las tarjetas.");
    }

    fn preview(&mut self, ui: &mut Ui, canvas: Rect, config: &mut AppConfig) {
        self.last_canvas = Some(canvas);
        let painter = ui
            .painter()
            .with_clip_rect(canvas.intersect(ui.clip_rect()));
        painter.rect_filled(canvas, 4, Color32::from_rgb(17, 24, 35));
        let cell = canvas.size() / CONSOLE_GRID as f32;
        for line in 0..=CONSOLE_GRID {
            let x = canvas.left() + cell.x * line as f32;
            let y = canvas.top() + cell.y * line as f32;
            let stroke = Stroke::new(1.0, Color32::from_rgb(44, 54, 69));
            painter.line_segment(
                [Pos2::new(x, canvas.top()), Pos2::new(x, canvas.bottom())],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(canvas.left(), y), Pos2::new(canvas.right(), y)],
                stroke,
            );
        }
        let mut select = None;
        for index in 0..config.console_layout.len() {
            let layout = &config.console_layout[index];
            let rect = group_rect(canvas, layout).shrink(3.0);
            let header = Rect::from_min_max(
                rect.min,
                Pos2::new(rect.right(), (rect.top() + 30.0).min(rect.bottom())),
            );
            let handle = Rect::from_min_max(rect.max - Vec2::splat(24.0), rect.max);
            let body = ui.interact(rect, ui.id().with(("layout_body", index)), Sense::click());
            let movement = ui.interact(
                header,
                ui.id().with(("layout_move", index)),
                Sense::click_and_drag(),
            );
            let resize = ui.interact(
                handle,
                ui.id().with(("layout_resize", index)),
                Sense::drag(),
            );
            if body.clicked() || movement.clicked() {
                select = Some(layout.group);
            }
            let kind = if resize.drag_started() {
                Some(DragKind::Resize)
            } else if movement.drag_started() {
                Some(DragKind::Move)
            } else {
                None
            };
            if let Some(kind) = kind {
                self.selected = layout.group;
                self.drag = Some(GroupDrag {
                    group: layout.group,
                    original: safe_placement(layout),
                    kind,
                });
            }
            if let Some(drag) = &self.drag {
                if drag.group == layout.group {
                    let response = if drag.kind == DragKind::Move {
                        &movement
                    } else {
                        &resize
                    };
                    if let Some(delta) = response.total_drag_delta() {
                        // This is the total displacement from the original rectangle,
                        // never a per-frame rounded increment (which would accumulate).
                        config.console_layout[index] =
                            dragged_layout(&drag.original, drag.kind, delta, cell);
                    }
                }
            }
        }
        if let Some(group) = select {
            self.selected = group;
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            self.drag = None;
        }
        let invalid = config.validate_layout().is_err();
        for layout in &config.console_layout {
            let rect = group_rect(canvas, layout).shrink(3.0);
            let color = if layout.group == ButtonGroup::Company {
                Color32::from_rgb(37, 74, 104)
            } else {
                Color32::from_rgb(55, 92, 69)
            };
            let border = if invalid {
                Color32::from_rgb(250, 105, 105)
            } else if self.selected == layout.group {
                Color32::from_rgb(97, 189, 245)
            } else {
                Color32::from_rgb(114, 127, 145)
            };
            painter.rect(
                rect,
                6,
                color,
                Stroke::new(
                    if self.selected == layout.group {
                        2.5
                    } else {
                        1.0
                    },
                    border,
                ),
                StrokeKind::Inside,
            );
            let group_painter = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
            group_painter.text(
                Pos2::new(rect.center().x, rect.top() + 15.0),
                Align2::CENTER_CENTER,
                layout.title(),
                FontId::proportional(13.0),
                Color32::WHITE,
            );
            let body = Rect::from_min_max(
                rect.min + Vec2::new(8.0, 35.0),
                rect.max - Vec2::new(8.0, 26.0),
            );
            let miniature = Vec2::new(
                (layout.card_width.clamp(140.0, 240.0) * canvas.width() / 1100.0).max(22.0),
                (layout.card_height.clamp(150.0, 260.0) * canvas.width() / 1100.0).max(25.0),
            );
            let columns = ((body.width() + 4.0) / (miniature.x + 4.0))
                .floor()
                .max(1.0) as usize;
            let count = config
                .buttons
                .iter()
                .filter(|button| button.group == layout.group)
                .count();
            for n in 0..count.min(48) {
                let pos = body.min
                    + Vec2::new(
                        (n % columns) as f32 * (miniature.x + 4.0),
                        (n / columns) as f32 * (miniature.y + 4.0),
                    );
                let card = Rect::from_min_size(pos, miniature);
                if card.bottom() > body.bottom() {
                    break;
                }
                group_painter.rect_filled(card, 3, Color32::from_rgb(46, 57, 73));
                group_painter.text(
                    card.center(),
                    Align2::CENTER_CENTER,
                    (n + 1).to_string(),
                    FontId::proportional(10.0),
                    Color32::LIGHT_GRAY,
                );
            }
            group_painter.text(
                Pos2::new(rect.left() + 8.0, rect.bottom() - 11.0),
                Align2::LEFT_CENTER,
                format!("{count} botones"),
                FontId::proportional(10.0),
                Color32::LIGHT_GRAY,
            );
            let corner = rect.max - Vec2::splat(4.0);
            group_painter.line_segment(
                [corner - Vec2::new(15.0, 0.0), corner - Vec2::new(0.0, 15.0)],
                Stroke::new(3.0, border),
            );
            group_painter.line_segment(
                [corner - Vec2::new(7.0, 0.0), corner - Vec2::new(0.0, 7.0)],
                Stroke::new(2.0, border),
            );
        }
    }
}

fn safe_placement(layout: &GroupLayout) -> GroupLayout {
    let mut safe = layout.clone();
    safe.columns = safe.columns.clamp(3, CONSOLE_GRID);
    safe.rows = safe.rows.clamp(3, CONSOLE_GRID);
    safe.column = safe.column.min(CONSOLE_GRID - safe.columns);
    safe.row = safe.row.min(CONSOLE_GRID - safe.rows);
    safe
}

fn group_rect(canvas: Rect, layout: &GroupLayout) -> Rect {
    let layout = safe_placement(layout);
    let cell = canvas.size() / CONSOLE_GRID as f32;
    Rect::from_min_size(
        canvas.min + cell * Vec2::new(layout.column as f32, layout.row as f32),
        cell * Vec2::new(layout.columns as f32, layout.rows as f32),
    )
}

fn dragged_layout(original: &GroupLayout, kind: DragKind, delta: Vec2, cell: Vec2) -> GroupLayout {
    let original = &safe_placement(original);
    let mut layout = original.clone();
    let dx = (delta.x / cell.x).round() as i16;
    let dy = (delta.y / cell.y).round() as i16;
    match kind {
        DragKind::Move => {
            layout.column = (original.column as i16 + dx)
                .clamp(0, (CONSOLE_GRID - original.columns) as i16)
                as u8;
            layout.row =
                (original.row as i16 + dy).clamp(0, (CONSOLE_GRID - original.rows) as i16) as u8;
        }
        DragKind::Resize => {
            layout.columns = (original.columns as i16 + dx)
                .clamp(3, (CONSOLE_GRID - original.column) as i16)
                as u8;
            layout.rows =
                (original.rows as i16 + dy).clamp(3, (CONSOLE_GRID - original.row) as i16) as u8;
        }
    }
    layout
}

#[derive(Clone, Copy)]
enum Preset {
    Columns,
    Rows,
    Swap,
    Reset,
}

fn apply_preset(config: &mut AppConfig, preset: Preset) {
    config.ensure_console_layout();
    if matches!(preset, Preset::Reset) {
        config.console_layout = GroupLayout::default_groups(140.0, 150.0);
        return;
    }
    if matches!(preset, Preset::Swap) {
        if config.console_layout.len() == 2 {
            let a = config.console_layout[0].clone();
            let b = config.console_layout[1].clone();
            let first = &mut config.console_layout[0];
            (first.column, first.row, first.columns, first.rows) =
                (b.column, b.row, b.columns, b.rows);
            let second = &mut config.console_layout[1];
            (second.column, second.row, second.columns, second.rows) =
                (a.column, a.row, a.columns, a.rows);
        }
        return;
    }
    for layout in &mut config.console_layout {
        let other = layout.group == ButtonGroup::Other;
        match preset {
            Preset::Columns => {
                layout.column = if other { 6 } else { 0 };
                layout.row = 0;
                layout.columns = 6;
                layout.rows = 12;
            }
            Preset::Rows => {
                layout.column = 0;
                layout.row = if other { 6 } else { 0 };
                layout.columns = 12;
                layout.rows = 6;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};

    fn pointer(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    fn frame(ctx: &Context, editor: &mut LayoutEditor, config: &mut AppConfig, events: Vec<Event>) {
        let _ = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))),
                events,
                ..Default::default()
            },
            |ui| editor.show(ui, config),
        );
    }
    fn ready() -> (Context, LayoutEditor, AppConfig) {
        let ctx = Context::default();
        let mut editor = LayoutEditor::default();
        let mut config = AppConfig::default();
        for _ in 0..3 {
            frame(&ctx, &mut editor, &mut config, vec![]);
        }
        (ctx, editor, config)
    }

    #[test]
    fn presets_keep_per_group_cards_and_preserve_radio_settings() {
        let mut config = AppConfig::default();
        config.ensure_console_layout();
        config.console_layout[0].card_width = 220.0;
        let channel = config.channels[0].id;
        let frequency = config.buttons[0].tone_a_hz;
        apply_preset(&mut config, Preset::Rows);
        assert!(config.validate_layout().is_ok());
        assert_eq!(config.console_layout[0].card_width, 220.0);
        assert_eq!(config.console_layout[1].row, 6);
        apply_preset(&mut config, Preset::Swap);
        assert_eq!(config.console_layout[0].row, 6);
        assert_eq!(config.console_layout[1].row, 0);
        assert!(config.validate_layout().is_ok());
        apply_preset(&mut config, Preset::Reset);
        assert_eq!(config.console_layout[0].card_width, 140.0);
        assert_eq!(config.channels[0].id, channel);
        assert_eq!(config.buttons[0].tone_a_hz, frequency);
    }

    #[test]
    fn preview_and_fixed_controls_fit_nine_hundred_by_six_hundred() {
        let (_, editor, config) = ready();
        let canvas = editor.last_canvas.unwrap();
        assert!(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0)).contains_rect(canvas));
        assert!(canvas.width() >= 300.0);
        assert!(canvas.height() >= 240.0);
        assert!(config.validate_layout().is_ok());
    }

    #[test]
    fn dragging_header_snaps_from_original_without_repeated_delta_accumulation() {
        let (ctx, mut editor, mut config) = ready();
        let canvas = editor.last_canvas.unwrap();
        let cell = canvas.size() / 12.0;
        let origin = group_rect(canvas, &config.console_layout[0]).min + Vec2::new(40.0, 15.0);
        frame(
            &ctx,
            &mut editor,
            &mut config,
            vec![Event::PointerMoved(origin), pointer(origin, true)],
        );
        let destination = origin + Vec2::new(cell.x * 2.0, 0.0);
        frame(
            &ctx,
            &mut editor,
            &mut config,
            vec![Event::PointerMoved(destination)],
        );
        let moved = config.console_layout[0].column;
        assert_eq!(moved, 2);
        for _ in 0..4 {
            frame(&ctx, &mut editor, &mut config, vec![]);
        }
        assert_eq!(config.console_layout[0].column, moved);
        assert!(
            config.validate_layout().is_err(),
            "Overlap must remain visible and block saving"
        );
        frame(
            &ctx,
            &mut editor,
            &mut config,
            vec![pointer(destination, false)],
        );
        assert!(editor.drag.is_none());
    }

    #[test]
    fn resizing_uses_one_total_displacement_and_clamps_to_canvas() {
        let (ctx, mut editor, mut config) = ready();
        let canvas = editor.last_canvas.unwrap();
        let cell = canvas.size() / 12.0;
        let original = config.console_layout[0].clone();
        let handle = group_rect(canvas, &original).max - Vec2::splat(13.0);
        frame(
            &ctx,
            &mut editor,
            &mut config,
            vec![Event::PointerMoved(handle), pointer(handle, true)],
        );
        let destination = handle - Vec2::new(cell.x * 2.0, cell.y * 3.0);
        frame(
            &ctx,
            &mut editor,
            &mut config,
            vec![Event::PointerMoved(destination)],
        );
        assert_eq!(config.console_layout[0].columns, 4);
        assert_eq!(config.console_layout[0].rows, 9);
        for _ in 0..3 {
            frame(&ctx, &mut editor, &mut config, vec![]);
        }
        assert_eq!(config.console_layout[0].columns, 4);
        assert_eq!(config.console_layout[0].rows, 9);
        assert!(config.validate_layout().is_ok());
        let clamped = dragged_layout(&original, DragKind::Resize, Vec2::splat(-10_000.0), cell);
        assert_eq!((clamped.columns, clamped.rows), (3, 3));
    }
    #[test]
    fn malformed_group_geometry_is_safe_to_preview_and_presets_can_recover() {
        let ctx = Context::default();
        let mut editor = LayoutEditor::default();
        let mut config = AppConfig::default();
        config.ensure_console_layout();
        let bad = &mut config.console_layout[1];
        bad.column = 255;
        bad.row = 255;
        bad.columns = 0;
        bad.rows = 255;
        assert!(config.validate_layout().is_err());
        for _ in 0..3 {
            frame(&ctx, &mut editor, &mut config, vec![]);
        }
        assert!(config.validate_layout().is_err());
        let rect = group_rect(editor.last_canvas.unwrap(), &config.console_layout[1]);
        assert!(editor.last_canvas.unwrap().contains_rect(rect));
        let moved = dragged_layout(
            &config.console_layout[1],
            DragKind::Resize,
            Vec2::splat(-1000.0),
            Vec2::splat(20.0),
        );
        assert!(moved.columns >= 3 && moved.rows >= 3);
        apply_preset(&mut config, Preset::Reset);
        assert!(config.validate_layout().is_ok());
    }
}
