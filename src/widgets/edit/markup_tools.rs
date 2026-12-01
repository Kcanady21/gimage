// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;

use super::LpEditMarkup;
use crate::application::LpApplication;
use crate::deps::*;
use crate::markup::shape::Shape;
use crate::util::gettext::{gettext, gettext_f};

const TOOL_KEY: &str = "markup-tool";
const COLOR_KEY: &str = "markup-color";
const WIDTH_KEY: &str = "markup-width";

const TOOLS: [(Tool, &str, gdk::Key); 5] = [
    (Tool::Draw(Shape::Pen), "pen", gdk::Key::p),
    (Tool::Draw(Shape::Highlighter), "highlighter", gdk::Key::h),
    (Tool::Draw(Shape::Arrow), "arrow", gdk::Key::a),
    (Tool::Draw(Shape::Rectangle), "rectangle", gdk::Key::r),
    (Tool::Eraser, "eraser", gdk::Key::x),
];

const PALETTE: [&str; 8] = [
    "#ff2929", "#ff8800", "#f9e040", "#26a269", "#3584e4", "#9141ac", "#000000", "#ffffff",
];

const WIDTHS: [f64; 3] = [3., 5., 9.];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Draw(Shape),
    Eraser,
}

#[derive(Debug)]
pub(super) struct ToolControls {
    tools: adw::ToggleGroup,
    widths: adw::ToggleGroup,
    color: Rc<Cell<gdk::RGBA>>,
}

impl ToolControls {
    pub(super) fn new(
        page: &LpEditMarkup,
        tools: &adw::ToggleGroup,
        widths: &adw::ToggleGroup,
        color_button: &gtk::MenuButton,
    ) -> Self {
        let settings = LpApplication::default().settings();
        let tool = settings.string(TOOL_KEY);
        let color = Rc::new(Cell::new(
            gdk::RGBA::parse(settings.string(COLOR_KEY)).unwrap_or_else(|_| palette_color(0)),
        ));
        let width = settings.double(WIDTH_KEY);

        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Global);
        let tool_labels = [
            gettext("Pen"),
            gettext("Highlighter"),
            gettext("Arrow"),
            gettext("Rectangle"),
            gettext("Eraser"),
        ];
        for ((_, name, key), label) in TOOLS.into_iter().zip(tool_labels) {
            let toggle = adw::Toggle::builder()
                .name(name)
                .label(&label)
                .tooltip(glib::markup_escape_text(&gettext_f(
                    "{} ({})",
                    [
                        label.as_str(),
                        key.to_upper().name().as_deref().unwrap_or_default(),
                    ],
                )))
                .build();
            tools.add(toggle);
            shortcuts.add_shortcut(gtk::Shortcut::new(
                Some(gtk::KeyvalTrigger::new(
                    key,
                    gdk::ModifierType::NO_MODIFIER_MASK,
                )),
                Some(gtk::CallbackAction::new(glib::clone!(
                    #[weak]
                    page,
                    #[weak]
                    tools,
                    #[upgrade_or]
                    glib::Propagation::Proceed,
                    move |_, _| {
                        if page.is_mapped() && page.is_active_page() && tools.is_sensitive() {
                            tools.set_active_name(Some(name));
                            glib::Propagation::Stop
                        } else {
                            glib::Propagation::Proceed
                        }
                    }
                ))),
            ));
        }
        page.add_controller(shortcuts);
        let name = TOOLS
            .iter()
            .find(|entry| entry.1 == tool)
            .map_or("pen", |entry| entry.1);
        tools.set_active_name(Some(name));

        let mut dots = Vec::new();
        let width_labels = [gettext("Thin"), gettext("Medium"), gettext("Thick")];
        for (width, label) in WIDTHS.into_iter().zip(width_labels) {
            let dot = gtk::DrawingArea::builder()
                .content_width(27)
                .content_height(27)
                .build();
            dot.set_draw_func(glib::clone!(
                #[weak]
                tools,
                move |area, cr, w, h| {
                    let radius = width * width_scale(selected_tool(&tools)) / 2.;
                    paint_dot(cr, w, h, &area.color(), radius);
                }
            ));
            widths.add(
                adw::Toggle::builder()
                    .label(&label)
                    .tooltip(glib::markup_escape_text(&label))
                    .child(&dot)
                    .build(),
            );
            dots.push(dot);
        }
        let preset = WIDTHS
            .iter()
            .position(|&preset| preset == width)
            .unwrap_or(1);
        widths.set_active(preset as u32);
        widths.connect_active_notify(glib::clone!(
            #[strong]
            settings,
            move |widths| {
                if let Some(&width) = WIDTHS.get(widths.active() as usize)
                    && let Err(err) = settings.set_double(WIDTH_KEY, width)
                {
                    tracing::warn!("Could not remember markup width: {err}");
                }
            }
        ));

        configure_palette(page, color_button, &settings, &color);
        let update_tool = glib::clone!(
            #[weak]
            widths,
            #[weak]
            color_button,
            move |tools: &adw::ToggleGroup| {
                let tool = selected_tool(tools);
                widths.set_sensitive(tool != Tool::Eraser);
                color_button.set_sensitive(tool != Tool::Eraser);
                for dot in &dots {
                    dot.queue_draw();
                }
            }
        );
        update_tool(tools);
        tools.connect_active_name_notify(move |tools| {
            update_tool(tools);
            if let Some(name) = tools.active_name()
                && let Err(err) = settings.set_string(TOOL_KEY, &name)
            {
                tracing::warn!("Could not remember markup tool: {err}");
            }
        });

        Self {
            tools: tools.clone(),
            widths: widths.clone(),
            color,
        }
    }

    pub(super) fn tool(&self) -> Tool {
        selected_tool(&self.tools)
    }

    pub(super) fn width(&self) -> f64 {
        WIDTHS
            .get(self.widths.active() as usize)
            .unwrap_or(&WIDTHS[1])
            * width_scale(self.tool())
    }

    pub(super) fn color(&self) -> (f64, f64, f64) {
        let color = self.color.get();
        (
            color.red().into(),
            color.green().into(),
            color.blue().into(),
        )
    }
}

fn selected_tool(group: &adw::ToggleGroup) -> Tool {
    TOOLS
        .get(group.active() as usize)
        .map_or(Tool::Draw(Shape::Pen), |entry| entry.0)
}

fn width_scale(tool: Tool) -> f64 {
    if tool == Tool::Draw(Shape::Highlighter) {
        3.
    } else {
        1.
    }
}

fn palette_color(index: usize) -> gdk::RGBA {
    gdk::RGBA::parse(PALETTE[index]).expect("a valid built-in swatch")
}

fn color_dot(color: Rc<Cell<gdk::RGBA>>) -> gtk::DrawingArea {
    let dot = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(18)
        .build();
    dot.set_draw_func(move |_, cr, width, height| paint_dot(cr, width, height, &color.get(), 7.));
    dot
}

fn paint_dot(cr: &cairo::Context, width: i32, height: i32, color: &gdk::RGBA, radius: f64) {
    cr.arc(
        f64::from(width) / 2.,
        f64::from(height) / 2.,
        radius,
        0.,
        std::f64::consts::TAU,
    );
    cr.set_source_rgb(
        color.red().into(),
        color.green().into(),
        color.blue().into(),
    );
    let _ = cr.fill_preserve();
    // A border keeps black and white distinguishable on matching backgrounds.
    cr.set_source_rgba(0.5, 0.5, 0.5, 0.7);
    cr.set_line_width(1.);
    let _ = cr.stroke();
}

fn configure_palette(
    page: &LpEditMarkup,
    button: &gtk::MenuButton,
    settings: &gio::Settings,
    color: &Rc<Cell<gdk::RGBA>>,
) {
    let dot = color_dot(color.clone());
    button.set_child(Some(&dot));
    let label = gettext("Markup Colour");
    button.update_property(&[Property::Label(&label)]);
    button.set_tooltip_text(Some(&label));

    let grid = gtk::Grid::builder()
        .row_spacing(4)
        .column_spacing(4)
        .build();
    let popover = gtk::Popover::new();
    popover.set_child(Some(&grid));
    button.set_popover(Some(&popover));

    let mut swatches = Vec::new();
    let color_labels = [
        gettext("Red"),
        gettext("Orange"),
        gettext("Yellow"),
        gettext("Green"),
        gettext("Blue"),
        gettext("Purple"),
        gettext("Black"),
        gettext("White"),
    ];
    for (index, label) in color_labels.into_iter().enumerate() {
        let swatch = gtk::ToggleButton::new();
        if let Some(first) = swatches.first() {
            swatch.set_group(Some(first));
        }
        swatch.update_property(&[Property::Label(&label)]);
        swatch.set_tooltip_text(Some(&label));
        swatch.set_child(Some(&color_dot(Rc::new(Cell::new(palette_color(index))))));
        grid.attach(&swatch, (index % 4) as i32, (index / 4) as i32, 1, 1);
        swatches.push(swatch);
    }

    let update = glib::clone!(
        #[weak]
        dot,
        #[strong]
        color,
        #[strong]
        settings,
        move |next: gdk::RGBA| {
            let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
            let hex = format!(
                "#{:02x}{:02x}{:02x}",
                byte(next.red()),
                byte(next.green()),
                byte(next.blue())
            );
            color.set(gdk::RGBA::parse(&hex).expect("a valid RGB colour"));
            dot.queue_draw();
            if let Err(err) = settings.set_string(COLOR_KEY, &hex) {
                tracing::warn!("Could not remember markup colour: {err}");
            }
        }
    );

    let custom = gtk::Button::with_label(&gettext("Custom…"));
    grid.attach(&custom, 0, 2, 4, 1);
    let sync_selection = {
        let swatches: Vec<_> = swatches.iter().map(|swatch| swatch.downgrade()).collect();
        let color = color.clone();
        move || {
            for (index, swatch) in swatches.iter().enumerate() {
                if let Some(swatch) = swatch.upgrade() {
                    swatch.set_active(color.get() == palette_color(index));
                }
            }
        }
    };
    sync_selection();
    for (index, swatch) in swatches.iter().enumerate() {
        swatch.connect_clicked(glib::clone!(
            #[weak]
            popover,
            #[strong]
            update,
            #[strong]
            sync_selection,
            move |_| {
                update(palette_color(index));
                sync_selection();
                popover.popdown();
            }
        ));
    }
    custom.connect_clicked(glib::clone!(
        #[weak]
        page,
        #[weak]
        popover,
        #[strong]
        color,
        move |_| {
            popover.popdown();
            let dialog = gtk::ColorDialog::builder()
                .title(gettext("Custom Markup Colour"))
                .with_alpha(false)
                .build();
            let parent = page.root().and_downcast::<gtk::Window>();
            let choice = dialog.choose_rgba_future(parent.as_ref(), Some(&color.get()));
            glib::spawn_future_local(glib::clone!(
                #[strong]
                update,
                #[strong]
                sync_selection,
                async move {
                    if let Ok(next) = choice.await {
                        update(next);
                        sync_selection();
                    }
                }
            ));
        }
    ));
}
