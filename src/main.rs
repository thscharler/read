#![cfg_attr(all(feature = "wgpu", windows), windows_subsystem = "windows")]

#[cfg(feature = "term")]
pub(crate) use rat_salsa;
#[cfg(feature = "wgpu")]
pub(crate) use rat_salsa_wgpu as rat_salsa;

use crate::rat_salsa::event::RenderedEvent;
#[cfg(feature = "term")]
use crate::rat_salsa::poll::PollCrossterm;
use crate::rat_salsa::poll::{PollRendered, PollTasks, PollTimers};
use crate::rat_salsa::timer::TimeOut;
use crate::rat_salsa::{Control, RunConfig, SalsaAppContext, SalsaContext, run_tui};
use anyhow::{Error, anyhow};
use configparser::ini::Ini;
use dirs::config_dir;
#[cfg(feature = "wgpu")]
use rat_salsa::backend::font::installed_mono_fonts;
#[cfg(feature = "wgpu")]
use rat_salsa::event::WindowEvent;
#[cfg(feature = "wgpu")]
use rat_salsa::event::{WindowEventState, winit_to_crossterm_event};
use rat_theme4::theme::SalsaTheme;
use rat_theme4::{StyleName, WidgetStyle, create_salsa_theme};
use rat_widget::event::{Dialog, HandleEvent, Outcome, ReadOnly, Regular, ct_event, event_flow};
use rat_widget::focus::{FocusBuilder, FocusFlag, HasFocus, Navigation};
use rat_widget::list::{List, ListItem, ListState};
use rat_widget::msgdialog::{MsgDialog, MsgDialogState};
use rat_widget::scrolled::{Scroll, ScrollbarPolicy};
use rat_widget::splitter::{ResizeConstraint, Split, SplitState, SplitType};
use rat_widget::text::HasScreenCursor;
use rat_widget::text::clipboard::cli::setup_cli_clipboard;
use rat_widget::textarea::{TextArea, TextAreaState, TextWrap};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::symbols;
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, StatefulWidget, Widget};
use std::env::args;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Error> {
    setup_logging()?;
    setup_cli_clipboard();

    let mut config = Config::load()?;

    let mut args = args();
    args.next();
    if let Some(dir) = args.next() {
        config.base = PathBuf::from(dir);
    }

    let mut global = Global::new(config);
    let mut state = Scenery::default();

    #[cfg(feature = "wgpu")]
    let run_cfg = {
        let mut r = RunConfig::new()?
            .window_title("Read")
            .poll(PollTasks::default())
            .poll(PollTimers::default())
            .poll(PollRendered);
        if !global.cfg.font.is_empty() {
            r = r.font_family(&global.cfg.font);
        }
        if global.cfg.font_size != 0 {
            r = r.font_size(global.cfg.font_size);
        }
        r
    };
    #[cfg(feature = "term")]
    let run_cfg = RunConfig::default()?
        .poll(PollCrossterm)
        .poll(PollTasks::default())
        .poll(PollTimers::default())
        .poll(PollRendered);

    run_tui(init, render, event, error, &mut global, &mut state, run_cfg)?;

    global.cfg.store(&state)?;

    Ok(())
}

/// Globally accessible data/state.
pub struct Global {
    ctx: SalsaAppContext<RdEvent, Error>,

    pub cfg: Config,
    pub theme: SalsaTheme,
}

impl SalsaContext<RdEvent, Error> for Global {
    fn set_salsa_ctx(&mut self, app_ctx: SalsaAppContext<RdEvent, Error>) {
        self.ctx = app_ctx;
    }

    #[inline(always)]
    fn salsa_ctx(&self) -> &SalsaAppContext<RdEvent, Error> {
        &self.ctx
    }
}

impl Global {
    pub fn new(cfg: Config) -> Self {
        let theme = create_salsa_theme(&cfg.theme);
        Self {
            ctx: Default::default(),
            cfg,
            theme,
        }
    }
}

/// Configuration.
#[derive(Debug)]
pub struct Config {
    delay: u64,
    base: PathBuf,
    theme: String,
    font: String,
    font_size: u32,
    split: Vec<u16>,
    split_hidden: Vec<u16>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            delay: 1000,
            base: PathBuf::from("."),
            theme: "EverForest Light".to_string(),
            font: Default::default(),
            font_size: 20,
            split: Default::default(),
            split_hidden: Default::default(),
        }
    }
}

impl Config {
    pub fn load() -> Result<Config, Error> {
        if let Some(config) = config_dir() {
            let cfg_path = config.join("read");
            fs::create_dir_all(&cfg_path)?;
            let cfg_file = cfg_path.join("read.ini");

            if cfg_file.exists() {
                let mut ini = Ini::new();
                match ini.load(cfg_file) {
                    Ok(_) => {}
                    Err(e) => {
                        return Err(anyhow!(e));
                    }
                }

                let s = ini.get("default", "split").unwrap_or("".into());
                let split = if s.is_empty() {
                    Default::default()
                } else {
                    s.split([','])
                        .map(|v| v.trim().parse::<u16>().unwrap_or(1))
                        .collect::<Vec<_>>()
                };
                let s = ini.get("default", "split_hidden").unwrap_or("".into());
                let split_hidden = if s.is_empty() {
                    Default::default()
                } else {
                    s.split([','])
                        .map(|v| v.trim().parse::<u16>().unwrap_or(1))
                        .collect::<Vec<_>>()
                };
                let delay = ini.get("", "delay").unwrap_or("1000".to_string()).parse()?;
                let base = ini.get("", "base").unwrap_or(".".to_string()).into();
                let theme = ini
                    .get("", "theme")
                    .unwrap_or("EverForest Light".to_string());
                let font = ini.get("", "font").unwrap_or_default();
                let font_size = ini
                    .get("", "font-size")
                    .unwrap_or("22".to_string())
                    .parse()?;

                Ok(Config {
                    delay,
                    base,
                    theme,
                    font,
                    font_size,
                    split,
                    split_hidden,
                })
            } else {
                Ok(Config::default())
            }
        } else {
            Ok(Config::default())
        }
    }

    pub fn store(&self, state: &Scenery) -> Result<(), Error> {
        if let Some(config) = config_dir() {
            let cfg_path = config.join("read");
            let cfg_file = cfg_path.join("read.ini");

            let mut ini = Ini::new();
            if cfg_file.exists() {
                match ini.load(&cfg_file) {
                    Ok(_) => {}
                    Err(e) => {
                        return Err(anyhow!(e));
                    }
                }
            }
            ini.set("", "delay", Some(self.delay.to_string()));
            ini.set("", "base", Some(self.base.to_string_lossy().to_string()));
            ini.set("", "theme", Some(self.theme.clone()));
            ini.set("", "font", Some(self.font.clone()));
            ini.set("", "font-size", Some(self.font_size.to_string()));
            let s = state
                .split
                .area_lengths()
                .iter()
                .fold(String::new(), |mut s, v| {
                    if !s.is_empty() {
                        s.push(',');
                    }
                    s.push_str(&v.to_string());
                    s
                });
            ini.set("default", "split", Some(s));
            let s = state
                .split
                .hidden_lengths()
                .iter()
                .fold(String::new(), |mut s, v| {
                    if !s.is_empty() {
                        s.push(',');
                    }
                    s.push_str(&v.to_string());
                    s
                });
            ini.set("default", "split_hidden", Some(s));

            ini.write(cfg_file)?;
        }

        Ok(())
    }
}

/// Application wide messages.
#[derive(Debug)]
pub enum RdEvent {
    Timer(TimeOut),
    Event(crossterm::event::Event),
    Rendered,
    Message(String),
    CfgChanged,
}

impl From<RenderedEvent> for RdEvent {
    fn from(_: RenderedEvent) -> Self {
        Self::Rendered
    }
}

impl From<TimeOut> for RdEvent {
    fn from(value: TimeOut) -> Self {
        Self::Timer(value)
    }
}

#[cfg(feature = "wgpu")]
impl TryFrom<(&WindowEvent, &WindowEventState)> for RdEvent {
    type Error = ();

    fn try_from(value: (&WindowEvent, &WindowEventState)) -> Result<Self, Self::Error> {
        winit_to_crossterm_event(value).map(|v| RdEvent::Event(v))
    }
}

impl From<crossterm::event::Event> for RdEvent {
    fn from(value: crossterm::event::Event) -> Self {
        Self::Event(value)
    }
}

#[derive(Debug)]
pub struct Scenery {
    pub edit: Option<usize>,
    pub txt_files: Vec<(String, PathBuf)>,

    pub split: SplitState,
    pub files: ListState,
    pub text: TextAreaState,

    pub error_dlg: MsgDialogState,
}

impl Default for Scenery {
    fn default() -> Self {
        Self {
            edit: Default::default(),
            txt_files: Default::default(),
            split: Default::default(),
            files: Default::default(),
            text: Default::default(),
            error_dlg: Default::default(),
        }
    }
}

impl HasFocus for Scenery {
    fn build(&self, builder: &mut FocusBuilder) {
        builder.widget(&self.split);
        builder.widget_navigate(&self.text, Navigation::Regular);
        builder.widget(&self.files);
    }

    fn focus(&self) -> FocusFlag {
        unimplemented!("unused")
    }

    fn area(&self) -> Rect {
        unimplemented!("unused")
    }
}

pub fn render(
    area: Rect,
    buf: &mut Buffer,
    state: &mut Scenery,
    ctx: &mut Global,
) -> Result<(), Error> {
    let split = Split::horizontal()
        .constraints([Constraint::Length(20), Constraint::Fill(1)])
        .resize_constraint(0, ResizeConstraint::Fixed)
        .split_type(SplitType::Scroll)
        .mark_offset(1)
        .styles(ctx.theme.style(WidgetStyle::SPLIT))
        .into_widget(area, &mut state.split);

    List::new(state.txt_files.iter().map(|v| ListItem::new(v.0.as_str())))
        .scroll(Scroll::new().styles(ctx.theme.style(WidgetStyle::SCROLL)))
        .styles(ctx.theme.style(WidgetStyle::LIST))
        .render(state.split.widget_areas[0], buf, &mut state.files);

    let lt = Layout::vertical([
        Constraint::Length(1), //
        Constraint::Fill(1),
    ])
    .split(state.split.widget_areas[1]);

    let name = if let Some(idx) = state.files.selected_checked() {
        &state.txt_files[idx].0
    } else {
        ""
    };
    if state.edit.is_some() {
        Line::from(format!("[editing] {}", name))
            .style(ctx.theme.style_style(Style::TITLE))
            .render(lt[0], buf);
    } else {
        Line::from(format!(" {}", name))
            .style(ctx.theme.style_style(Style::TITLE))
            .render(lt[0], buf);
    }
    if state.edit.is_some() {
        ctx.set_window_title(format!("[editing] {}", name));
    } else {
        ctx.set_window_title(format!(" {}", name));
    }

    TextArea::new()
        .block(
            Block::new()
                .borders(Borders::LEFT)
                .border_set(symbols::border::EMPTY),
        )
        .vscroll(
            Scroll::new()
                .policy(ScrollbarPolicy::Collapse)
                .start_margin(3),
        )
        .text_wrap(TextWrap::Word(8))
        .styles(ctx.theme.style(WidgetStyle::TEXTVIEW))
        .render(lt[1], buf, &mut state.text);

    split.render(area, buf, &mut state.split);

    if state.error_dlg.active() {
        MsgDialog::new()
            .styles(ctx.theme.style(WidgetStyle::MSG_DIALOG))
            .render(area, buf, &mut state.error_dlg);
    }

    ctx.set_screen_cursor(state.text.screen_cursor());

    Ok(())
}

pub fn init(state: &mut Scenery, ctx: &mut Global) -> Result<(), Error> {
    ctx.set_focus(FocusBuilder::build_for(state));

    state
        .split
        .restore_lengths(&ctx.cfg.split, &ctx.cfg.split_hidden, Direction::Horizontal);

    if state.split.is_hidden(0) {
        ctx.focus().focus(&state.text);
    } else {
        ctx.focus().focus(&state.files);
    }

    load_files(state, ctx)?;
    if state.txt_files.len() > 0 {
        state.files.select(Some(0));
    }
    read_file(state)?;

    Ok(())
}

pub fn event(
    event: &RdEvent,
    state: &mut Scenery,
    ctx: &mut Global,
) -> Result<Control<RdEvent>, Error> {
    match event {
        RdEvent::Rendered => event_flow!({
            ctx.set_focus(FocusBuilder::rebuild_for(state, ctx.take_focus()));
            Control::Continue
        }),
        RdEvent::Message(s) => event_flow!({
            state.error_dlg.append(s.as_str());
            Control::Changed
        }),
        RdEvent::CfgChanged => event_flow!({
            #[cfg(feature = "wgpu")]
            {
                ctx.cfg.font = ctx.font_family();
                ctx.cfg.font_size = ctx.font_size();
            }
            ctx.cfg.theme = ctx.theme.name.clone();
            Control::Continue
        }),
        _ => {}
    }

    if let RdEvent::Event(event) = event {
        match &event {
            ct_event!(resized) => event_flow!({
                ctx.queue_event(RdEvent::CfgChanged);
                Control::Changed
            }),
            ct_event!(focus_gained) => event_flow!(reload_files(state, ctx)?),
            ct_event!(key press CONTROL-'q') => event_flow!(Control::Quit),
            _ => {}
        };

        event_flow!({
            if state.error_dlg.active() {
                state.error_dlg.handle(event, Dialog).into()
            } else {
                Control::Continue
            }
        });

        ctx.handle_focus(event);

        match event {
            ct_event!(keycode press F(2)) => event_flow!(flip_edit(state, ctx)?),
            ct_event!(keycode press Insert) => event_flow!(insert_new(state, ctx)?),
            ct_event!(keycode press F(3)) => event_flow!(flip_files(state, ctx)?),
            #[cfg(feature = "wgpu")]
            ct_event!(keycode press F(7)) => event_flow!(next_font(ctx)?),
            #[cfg(feature = "wgpu")]
            ct_event!(keycode press SHIFT-F(7)) => event_flow!(prev_font(ctx)?),
            ct_event!(keycode press F(8)) => event_flow!(next_theme(ctx)?),
            ct_event!(keycode press SHIFT-F(8)) => event_flow!(prev_theme(ctx)?),

            ct_event!(key press '+') => event_flow!({
                if state.edit.is_some() {
                    match save_current(state, ctx) {
                        Ok(_) => {}
                        Err(e) => {
                            state.files.select(state.edit);
                            return Err(e);
                        }
                    };
                }

                state.files.move_down(1);
                read_file(state)?;
                Control::Changed
            }),
            ct_event!(key press '-') => event_flow!({
                if state.edit.is_some() {
                    match save_current(state, ctx) {
                        Ok(_) => {}
                        Err(e) => {
                            state.files.select(state.edit);
                            return Err(e);
                        }
                    };
                }

                state.files.move_up(1);
                read_file(state)?;
                Control::Changed
            }),
            _ => {}
        }

        event_flow!(state.split.handle(event, Regular));

        if state.edit.is_some() {
            match state.files.handle(event, Regular) {
                Outcome::Changed => event_flow!({
                    match save_current(state, ctx) {
                        Ok(_) => {}
                        Err(e) => {
                            state.files.select(state.edit);
                            return Err(e);
                        }
                    };
                    Control::Changed
                }),
                r => event_flow!(r),
            }
            event_flow!(state.text.handle(event, Regular));
        } else {
            event_flow!(match state.files.handle(event, Regular) {
                Outcome::Changed => {
                    read_file(state)?;
                    Control::Changed
                }
                r => r.into(),
            });
            event_flow!(state.text.handle(event, ReadOnly));
        }
    }

    Ok(Control::Continue)
}

fn insert_new(state: &mut Scenery, ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    if state.edit.is_some() {
        save_current(state, ctx)?;
    } else {
        let idx = state.files.selected_checked().unwrap_or(0);
        state
            .txt_files
            .insert(idx, (String::default(), PathBuf::default()));
        state.text.clear();
        state.edit = Some(idx);
        ctx.focus().focus(&state.text);
    }
    Ok(Control::Changed)
}

fn flip_edit(state: &mut Scenery, ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    if state.edit.is_some() {
        save_current(state, ctx)?;
    } else {
        if let Some(idx) = state.files.selected_checked() {
            state.edit = Some(idx);
            ctx.focus().focus(&state.text);
        }
    }
    Ok(Control::Changed)
}

fn save_current(state: &mut Scenery, ctx: &mut Global) -> Result<(), Error> {
    if let Some(idx) = state.edit {
        let (mut name, mut file) = state.txt_files[idx].clone();

        if name.is_empty() {
            let sel = state.text.selected_text();
            if sel.is_empty() && !state.text.is_empty() {
                return Err(anyhow!("select text for file-name"));
            }
            name = sel.to_string();
            file = ctx.cfg.base.join(&name).with_extension("txt");
            state.txt_files[idx] = (name.clone(), file.clone());
        }

        if name.is_empty() {
            state.txt_files.remove(idx);
            if idx >= state.txt_files.len() {
                state.files.select(Some(state.txt_files.len() - 1));
            }
            read_file(state)?;
            state.edit = None;
        } else {
            fs::write(file, state.text.text())?;
            state.edit = None;
        }
    }
    Ok(())
}

fn reload_files(state: &mut Scenery, ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    if state.edit.is_some() {
        return Ok(Control::Continue);
    }

    let sel = if let Some(sel_idx) = state.files.selected_checked() {
        Some((
            sel_idx,
            state.txt_files[sel_idx].0.clone(),
            state.txt_files[sel_idx].1.clone(),
        ))
    } else {
        None
    };

    load_files(state, ctx)?;

    if state.txt_files.is_empty() {
        state.files.select(None);
        state.text.clear();
    } else {
        let idx = if let Some(sel) = &sel {
            state
                .txt_files
                .iter()
                .position(|v| sel.1 == v.1)
                .unwrap_or(sel.0)
        } else {
            0
        };

        state.files.select(Some(idx));
        if let Some(sel) = &sel {
            if state.txt_files[idx].0 != sel.1 {
                read_file(state)?;
            }
        }
    }

    Ok(Control::Changed)
}

fn load_files(state: &mut Scenery, ctx: &Global) -> Result<(), Error> {
    state.txt_files.clear();
    for f in fs::read_dir(&ctx.cfg.base)? {
        let f = f?;
        let m = f.metadata()?;
        if m.is_file() && f.file_name().to_string_lossy().ends_with(".txt") {
            let name = f
                .path()
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            state.txt_files.push((name, f.path()));
        }
    }
    state
        .txt_files
        .sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

    state.files.rows_changed(state.txt_files.len());

    Ok(())
}

fn read_file(state: &mut Scenery) -> Result<(), Error> {
    if let Some(idx) = state.files.selected_checked() {
        let f = &state.txt_files[idx].1;

        let txt = fs::read(f)?;
        let txt = String::from_utf8_lossy(&txt);
        let mut buf = String::new();
        for l in txt.lines() {
            if !l.is_empty() {
                buf.push_str(l.trim());
                buf.push(' ');
            } else {
                buf.push_str("\n\n");
            }
        }
        state.text.set_text(buf);
    } else {
        state.text.clear();
    }
    Ok(())
}

fn flip_files(state: &mut Scenery, ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    if state.split.is_hidden(0) {
        state.split.show_split(0);
    } else {
        state.split.hide_split(0);
    }

    if !state.split.is_hidden(0) {
        ctx.focus().focus(&state.files);
    } else {
        ctx.focus().focus(&state.text);
    }

    Ok(Control::Changed)
}

fn next_theme(ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    let themes = rat_theme4::salsa_themes();
    let idx = themes
        .iter()
        .position(|v| *v == &ctx.theme.name)
        .unwrap_or(0);
    if idx + 1 < themes.len() {
        ctx.theme = create_salsa_theme(themes[idx + 1]);
    } else {
        ctx.theme = create_salsa_theme(themes[0]);
    }
    ctx.queue_event(RdEvent::CfgChanged);
    Ok(Control::Changed)
}

fn prev_theme(ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    let themes = rat_theme4::salsa_themes();
    let idx = themes
        .iter()
        .position(|v| *v == &ctx.theme.name)
        .unwrap_or(0);
    if idx > 0 {
        ctx.theme = create_salsa_theme(themes[idx - 1]);
    } else {
        ctx.theme = create_salsa_theme(themes[themes.len() - 1]);
    }
    ctx.queue_event(RdEvent::CfgChanged);
    Ok(Control::Changed)
}

#[cfg(feature = "wgpu")]
fn next_font(ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    let fonts = installed_mono_fonts();
    let idx = fonts
        .iter()
        .position(|v| v == &ctx.font_family())
        .unwrap_or(0);
    if idx + 1 < fonts.len() {
        _ = ctx.set_font_family(&fonts[idx + 1]);
    } else {
        _ = ctx.set_font_family(&fonts[0]);
    }
    Ok(Control::Changed)
}

#[cfg(feature = "wgpu")]
fn prev_font(ctx: &mut Global) -> Result<Control<RdEvent>, Error> {
    let fonts = installed_mono_fonts();
    let idx = fonts
        .iter()
        .position(|v| v == &ctx.font_family())
        .unwrap_or(0);
    if idx > 1 {
        _ = ctx.set_font_family(&fonts[idx - 1]);
    } else {
        _ = ctx.set_font_family(&fonts[fonts.len() - 1]);
    }
    Ok(Control::Changed)
}

pub fn error(
    event: Error,
    state: &mut Scenery,
    _ctx: &mut Global,
) -> Result<Control<RdEvent>, Error> {
    state.error_dlg.append(format!("{:?}", &*event).as_str());
    Ok(Control::Changed)
}

fn setup_logging() -> Result<(), Error> {
    let log_path = PathBuf::from(".");
    let log_file = log_path.join("log.log");
    _ = fs::remove_file(&log_file);
    fern::Dispatch::new()
        .format(|out, message, _record| {
            out.finish(format_args!("{}", message)) //
        })
        .level(log::LevelFilter::Debug)
        .chain(fern::log_file(&log_file)?)
        .apply()?;
    Ok(())
}
