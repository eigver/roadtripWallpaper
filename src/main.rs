mod config;
mod scene;
mod world;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use config::AppConfig;
use gtk4::{
    Application, ApplicationWindow, Button, CheckButton, ComboBoxText, DrawingArea, Entry, Grid,
    Label, Orientation, SpinButton, gio, glib, prelude::*,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use scene::SceneRenderer;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "roadtrip-wallpaper",
    version,
    about = "Procedural live wallpaper for Hyprland"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Path to a TOML configuration file
    #[arg(long, global = true)]
    config: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Run as a real Wayland background-layer wallpaper (default)
    Run,
    /// Open a regular preview window; useful for debugging
    Preview,
    /// Write a default configuration file if it does not exist
    Init,
    /// Print the resolved configuration
    ShowConfig,
    /// Open the GTK settings window
    Settings,
    /// Install and start a per-user systemd service
    InstallService,
    /// Stop and remove the per-user systemd service
    UninstallService,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();
    let config_path = cli.config.unwrap_or_else(default_config_path);
    let config = AppConfig::load_or_default(&config_path)?;

    match cli.command.unwrap_or(Command::Run) {
        Command::Init => {
            if config_path.exists() {
                println!("Configuration already exists: {}", config_path.display());
            } else {
                config.save(&config_path)?;
                println!("Created {}", config_path.display());
            }
        }
        Command::ShowConfig => println!("{}", toml::to_string_pretty(&config)?),
        Command::Run => run_wallpaper(config, config_path, false)?,
        Command::Preview => run_wallpaper(config, config_path, true)?,
        Command::Settings => run_settings(config, config_path)?,
        Command::InstallService => install_service(&config_path)?,
        Command::UninstallService => uninstall_service()?,
    }
    Ok(())
}

fn default_config_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("roadtrip/config.toml")
}

fn run_wallpaper(config: AppConfig, config_path: PathBuf, preview: bool) -> Result<()> {
    let app = Application::builder()
        .application_id("io.eigver.roadtripwallpaper")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let shared_config = Rc::new(RefCell::new(config));
    let shared_renderer = Rc::new(RefCell::new(SceneRenderer::new(&shared_config.borrow())));
    let config_file = Rc::new(config_path);

    let config_for_activate = Rc::clone(&shared_config);
    let renderer_for_activate = Rc::clone(&shared_renderer);
    let path_for_activate = Rc::clone(&config_file);
    app.connect_activate(move |app| {
        if !preview && !gtk4_layer_shell::is_supported() {
            tracing::error!("Layer-shell protocol is not available in this Wayland session. Try `roadtrip preview` to inspect the renderer in a normal window.");
            app.quit();
            return;
        }
        let areas: Rc<RefCell<Vec<DrawingArea>>> = Rc::new(RefCell::new(Vec::new()));
        let monitors = if preview {
            Vec::new()
        } else {
            let display = gtk4::gdk::Display::default();
            display.map(|d| {
                let model = d.monitors();
                (0..model.n_items())
                    .filter_map(|i| model.item(i))
                    .filter_map(|obj| obj.downcast::<gtk4::gdk::Monitor>().ok())
                    .collect::<Vec<_>>()
            }).unwrap_or_default()
        };

        let monitor_count = if preview { 1 } else { monitors.len().max(1) };
        for index in 0..monitor_count {
            let window = ApplicationWindow::builder()
                .application(app)
                .title(if preview { "Roadtrip Wallpaper — Preview" } else { "Roadtrip Wallpaper" })
                .default_width(if preview { 1600 } else { 1 })
                .default_height(if preview { 900 } else { 1 })
                .build();
            let area = DrawingArea::new();
            area.set_hexpand(true);
            area.set_vexpand(true);
            area.set_content_width(if preview { 1280 } else { 1 });
            area.set_content_height(if preview { 720 } else { 1 });

            let renderer_for_draw = Rc::clone(&renderer_for_activate);
            let config_for_draw = Rc::clone(&config_for_activate);
            let allocation_logged = Rc::new(std::cell::Cell::new(false));
            let allocation_logged_for_draw = Rc::clone(&allocation_logged);
            area.set_draw_func(move |_area, ctx, width, height| {
                if !allocation_logged_for_draw.replace(true) {
                    tracing::info!(
                        width, height, gtk_scale_factor = _area.scale_factor(),
                        "Wallpaper drawing-area allocation (GTK logical units)"
                    );
                }
                let cfg = config_for_draw.borrow();
                let renderer = renderer_for_draw.borrow();
                let factor = cfg.render.pixel_scale.max(1) as i32;
                if factor <= 1 {
                    renderer.render(ctx, width as f64, height as f64, &cfg);
                } else {
                    let rw = (width / factor).max(1);
                    let rh = (height / factor).max(1);
                    if let Ok(surface) = gtk4::cairo::ImageSurface::create(gtk4::cairo::Format::ARgb32, rw, rh) {
                        if let Ok(offscreen) = gtk4::cairo::Context::new(&surface) {
                            offscreen.set_antialias(gtk4::cairo::Antialias::None);
                            renderer.render(&offscreen, rw as f64, rh as f64, &cfg);
                            surface.flush();
                            let _ = ctx.save();
                            ctx.scale(width as f64 / rw as f64, height as f64 / rh as f64);
                            let _ = ctx.set_source_surface(&surface, 0.0, 0.0);
                            ctx.source().set_filter(gtk4::cairo::Filter::Nearest);
                            let _ = ctx.paint();
                            let _ = ctx.restore();
                        } else {
                            renderer.render(ctx, width as f64, height as f64, &cfg);
                        }
                    } else {
                        renderer.render(ctx, width as f64, height as f64, &cfg);
                    }
                }
            });

            if !preview {
                window.init_layer_shell();
                window.set_layer(Layer::Background);
                window.set_anchor(Edge::Left, true);
                window.set_anchor(Edge::Right, true);
                window.set_anchor(Edge::Top, true);
                window.set_anchor(Edge::Bottom, true);
                window.set_exclusive_zone(0);
                window.set_keyboard_mode(KeyboardMode::None);
                window.set_namespace(Some("roadtrip-wallpaper"));
                if let Some(monitor) = monitors.get(index) {
                    window.set_monitor(Some(monitor));
                }
                window.connect_realize(|win| {
                    if let Some(surface) = win.surface() {
                        let empty_region = gtk4::cairo::Region::create();
                        surface.set_input_region(Some(&empty_region));
                    }
                });
                window.set_decorated(false);
                // window.set_resizable(false);   <-- УБРАТЬ эту строку
            }

            window.set_child(Some(&area));
            window.present();
            areas.borrow_mut().push(area.clone());
        }

        // Exactly one frame-clock callback advances simulation; all monitor surfaces render
        // the same world clock, so duplicated outputs stay synchronized.
        if let Some(primary_area) = areas.borrow().first().cloned() {
            let areas_for_tick = Rc::clone(&areas);
            let config_for_tick = Rc::clone(&config_for_activate);
            let renderer_for_tick = Rc::clone(&renderer_for_activate);
            let path_for_tick = PathBuf::from(path_for_activate.as_path());
            let last_draw = Rc::new(RefCell::new(Instant::now()));
            let last_check = Rc::new(RefCell::new(Instant::now()));
            let last_modified = Rc::new(RefCell::new(
                std::fs::metadata(&path_for_tick).and_then(|m| m.modified()).ok(),
            ));
            let last_modified_for_tick = Rc::clone(&last_modified);

            primary_area.add_tick_callback(move |_widget, _clock| {
                let now = Instant::now();
                if now.duration_since(*last_check.borrow()) >= Duration::from_millis(900) {
                    *last_check.borrow_mut() = now;
                    let modified = std::fs::metadata(&path_for_tick).and_then(|m| m.modified()).ok();
                    let previous_modified = last_modified_for_tick.borrow().clone();
                    if modified.is_some() && modified != previous_modified {
                        match AppConfig::load_or_default(&path_for_tick) {
                            Ok(new_config) => {
                                *config_for_tick.borrow_mut() = new_config.clone();
                                renderer_for_tick.borrow_mut().reload_car_assets(&new_config);
                                *last_modified_for_tick.borrow_mut() = modified;
                                tracing::info!(path = %path_for_tick.display(), "Reloaded configuration");
                            }
                            Err(error) => tracing::warn!(%error, "Configuration reload failed; keeping previous settings"),
                        }
                    }
                }

                let cfg = config_for_tick.borrow().clone();
                let frame_interval = Duration::from_secs_f64(1.0 / cfg.render.fps_limit.max(1) as f64);
                if now.duration_since(*last_draw.borrow()) >= frame_interval {
                    // Advance by the full elapsed interval since the previous rendered frame.
                    // This keeps world speed correct when the compositor refresh rate is higher
                    // than the configured FPS cap (for example 200 Hz display / 60 FPS wallpaper).
                    let simulation_dt = now.duration_since(*last_draw.borrow()).as_secs_f32().min(1.0);
                    renderer_for_tick.borrow_mut().advance(simulation_dt, &cfg);
                    *last_draw.borrow_mut() = now;
                    for area in areas_for_tick.borrow().iter() { area.queue_draw(); }
                }
                glib::ControlFlow::Continue
            });
        }
        tracing::info!(preview, monitors = monitor_count, "Roadtrip wallpaper started");
    });

    let status = run_gtk_application(&app);
    if status != glib::ExitCode::SUCCESS {
        bail!("GTK application exited with status {status:?}");
    }
    Ok(())
}

fn run_settings(config: AppConfig, config_path: PathBuf) -> Result<()> {
    let app = Application::builder()
        .application_id("io.eigver.roadtripwallpaper.settings")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let initial = Rc::new(config);
    let path = Rc::new(config_path);
    app.connect_activate(move |app| {
        let window = ApplicationWindow::builder()
            .application(app)
            .title("Roadtrip Wallpaper — Settings")
            .default_width(620)
            .default_height(860)
            .build();
        let outer = gtk4::Box::new(Orientation::Vertical, 14);
        outer.set_margin_top(18);
        outer.set_margin_bottom(18);
        outer.set_margin_start(20);
        outer.set_margin_end(20);

        let title = Label::new(Some("Roadtrip Wallpaper"));
        title.add_css_class("title-1");
        title.set_halign(gtk4::Align::Start);
        outer.append(&title);
        let subtitle = Label::new(Some(
            "Изменения сохраняются в TOML и автоматически подхватываются обоями.",
        ));
        subtitle.set_wrap(true);
        subtitle.set_halign(gtk4::Align::Start);
        outer.append(&subtitle);

        let grid = Grid::new();
        grid.set_row_spacing(10);
        grid.set_column_spacing(18);
        grid.set_hexpand(true);
        outer.append(&grid);

        let speed = SpinButton::with_range(0.0, 2000.0, 5.0);
        speed.set_value(initial.car.speed as f64);
        add_setting(&grid, 0, "Скорость мира", &speed);

        let direction = ComboBoxText::new();
        direction.append(Some("1"), "Вправо");
        direction.append(Some("-1"), "Влево");
        direction.set_active_id(Some(if initial.car.direction < 0 { "-1" } else { "1" }));
        add_setting(&grid, 1, "Направление движения", &direction);

        let anchor = SpinButton::with_range(0.08, 0.92, 0.01);
        anchor.set_digits(2);
        anchor.set_value(initial.car.screen_anchor as f64);
        add_setting(&grid, 2, "Позиция машины (0–1)", &anchor);

        let bob = SpinButton::with_range(0.0, 30.0, 0.5);
        bob.set_value(initial.car.bob_strength as f64);
        add_setting(&grid, 3, "Сила подвески", &bob);

        let fps = SpinButton::with_range(1.0, 240.0, 1.0);
        fps.set_value(initial.render.fps_limit as f64);
        add_setting(&grid, 4, "Лимит FPS", &fps);

        let day_length = SpinButton::with_range(1.0, 1440.0, 1.0);
        day_length.set_value(initial.environment.day_length_minutes as f64);
        add_setting(&grid, 5, "Длина дня (минуты)", &day_length);

        let start_time = SpinButton::with_range(0.0, 0.99, 0.01);
        start_time.set_digits(2);
        start_time.set_value(initial.environment.start_time as f64);
        add_setting(&grid, 6, "Начало времени суток", &start_time);

        let weather = ComboBoxText::new();
        for (id, name) in [
            ("auto", "Автоматически"),
            ("clear", "Ясно"),
            ("rain", "Дождь"),
            ("snow", "Снег"),
            ("fog", "Туман"),
            ("storm", "Гроза"),
        ] {
            weather.append(Some(id), name);
        }
        weather.set_active_id(Some(initial.environment.weather.as_str()));
        add_setting(&grid, 7, "Погода", &weather);

        let weather_interval = SpinButton::with_range(0.5, 1440.0, 0.5);
        weather_interval.set_value(initial.environment.weather_change_minutes as f64);
        add_setting(&grid, 8, "Интервал погоды (минуты)", &weather_interval);

        let sprite = Entry::new();
        sprite.set_text(&initial.car.sprite);
        add_setting(&grid, 10, "PNG машины", &sprite);

        let pixel_scale = SpinButton::with_range(1.0, 4.0, 1.0);
        pixel_scale.set_value(initial.render.pixel_scale as f64);
        add_setting(&grid, 11, "Pixel scale (размер пикселя)", &pixel_scale);

        let parallax = SpinButton::with_range(0.0, 3.0, 0.1);
        parallax.set_digits(1);
        parallax.set_value(initial.render.parallax_strength as f64);
        add_setting(&grid, 12, "Сила параллакса", &parallax);

        let day_cycle = CheckButton::with_label("Включить смену дня и ночи");
        day_cycle.set_active(initial.environment.day_cycle);
        outer.append(&day_cycle);
        let auto_car =
            CheckButton::with_label("Автоматически менять машину (если есть несколько PNG)");
        auto_car.set_active(initial.car.auto_change);
        outer.append(&auto_car);

        let car_interval = SpinButton::with_range(0.1, 1440.0, 1.0);
        car_interval.set_value(initial.car.change_interval_minutes as f64);
        add_setting(&grid, 9, "Интервал смены машины (минуты)", &car_interval);

        let actions = gtk4::Box::new(Orientation::Horizontal, 10);
        let save = Button::with_label("Сохранить");
        save.add_css_class("suggested-action");
        let close = Button::with_label("Закрыть");
        actions.append(&save);
        actions.append(&close);
        outer.append(&actions);
        let status = Label::new(None);
        status.set_halign(gtk4::Align::Start);
        status.set_wrap(true);
        outer.append(&status);

        let original = (*initial).clone();
        let config_file = PathBuf::from(path.as_path());
        let status_for_save = status.clone();
        save.connect_clicked(move |_| {
            let mut changed = original.clone();
            changed.car.speed = speed.value() as f32;
            changed.car.direction = direction
                .active_id()
                .and_then(|v| v.parse::<i8>().ok())
                .unwrap_or(1);
            changed.car.screen_anchor = anchor.value() as f32;
            changed.car.bob_strength = bob.value() as f32;
            changed.car.auto_change = auto_car.is_active();
            changed.car.change_interval_minutes = car_interval.value() as f32;
            changed.car.sprite = sprite.text().to_string();
            changed.render.pixel_scale = pixel_scale.value() as u32;
            changed.render.parallax_strength = parallax.value() as f32;
            changed.render.fps_limit = fps.value() as u32;
            changed.environment.day_length_minutes = day_length.value() as f32;
            changed.environment.start_time = start_time.value() as f32;
            changed.environment.day_cycle = day_cycle.is_active();
            changed.environment.weather = weather
                .active_id()
                .map(|v| v.to_string())
                .unwrap_or_else(|| "auto".into());
            changed.environment.weather_change_minutes = weather_interval.value() as f32;
            changed.sanitize();
            match changed.save(&config_file) {
                Ok(()) => status_for_save.set_text(&format!(
                    "Сохранено: {}\nОбои применят параметры автоматически.",
                    config_file.display()
                )),
                Err(error) => status_for_save.set_text(&format!("Ошибка сохранения: {error:#}")),
            }
        });
        let window_for_close = window.clone();
        close.connect_clicked(move |_| window_for_close.close());
        window.set_child(Some(&outer));
        window.present();
    });
    let status = run_gtk_application(&app);
    if status != glib::ExitCode::SUCCESS {
        bail!("Settings window exited with status {status:?}");
    }
    Ok(())
}

fn run_gtk_application(app: &Application) -> glib::ExitCode {
    // Clap has already parsed the real command line. Pass only argv[0] to GApplication so
    // GTK does not try to parse our subcommand (`run`, `preview`, `settings`, etc.) again.
    let argv0 = std::env::args_os()
        .next()
        .unwrap_or_else(|| "roadtrip-wallpaper".into());
    app.run_with_args_os(&[argv0])
}

fn add_setting(grid: &Grid, row: i32, title: &str, widget: &impl IsA<gtk4::Widget>) {
    let label = Label::new(Some(title));
    label.set_halign(gtk4::Align::Start);
    grid.attach(&label, 0, row, 1, 1);
    grid.attach(widget, 1, row, 1, 1);
}

fn install_service(config_path: &std::path::Path) -> Result<()> {
    let executable = std::env::current_exe().context("finding executable path")?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")?;
    let unit_dir = home.join(".config/systemd/user");
    std::fs::create_dir_all(&unit_dir)
        .with_context(|| format!("creating {}", unit_dir.display()))?;
    let unit_path = unit_dir.join("roadtrip-wallpaper.service");
    let config_path = if config_path.is_absolute() {
        config_path.to_path_buf()
    } else {
        std::env::current_dir()?.join(config_path)
    };
    let working_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let content = format!(
        "[Unit]\nDescription=Roadtrip procedural live wallpaper\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n[Service]\nType=simple\nExecStart={} run --config {}\nWorkingDirectory={}\nRestart=on-failure\nRestartSec=3\nEnvironment=RUST_LOG=info\n\n[Install]\nWantedBy=graphical-session.target\n",
        systemd_quote(&executable),
        systemd_quote(&config_path),
        systemd_quote(&working_dir)
    );
    std::fs::write(&unit_path, content)
        .with_context(|| format!("writing {}", unit_path.display()))?;
    run_systemctl(&["--user", "daemon-reload"])?;
    run_systemctl(&["--user", "enable", "--now", "roadtrip-wallpaper.service"])?;
    println!("Installed and started {}", unit_path.display());
    println!("Logs: journalctl --user -u roadtrip-wallpaper.service -f");
    Ok(())
}

fn uninstall_service() -> Result<()> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")?;
    let unit_path = home.join(".config/systemd/user/roadtrip-wallpaper.service");
    let _ = run_systemctl(&["--user", "disable", "--now", "roadtrip-wallpaper.service"]);
    if unit_path.exists() {
        std::fs::remove_file(&unit_path)?;
    }
    run_systemctl(&["--user", "daemon-reload"])?;
    println!("Removed Roadtrip user service");
    Ok(())
}

fn run_systemctl(args: &[&str]) -> Result<()> {
    let status = std::process::Command::new("systemctl")
        .args(args)
        .status()
        .with_context(|| format!("running systemctl {}", args.join(" ")))?;
    if !status.success() {
        bail!("systemctl {} failed with status {status}", args.join(" "));
    }
    Ok(())
}

fn systemd_quote(path: &std::path::Path) -> String {
    let escaped = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}
