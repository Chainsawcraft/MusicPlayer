mod artwork;
mod audio;
mod config;
mod library;
mod mpris;
mod playlists;
mod ui;
mod discord_rpc;

use iced::{theme, window, Size, Theme};

use crate::config::color::ToIcedColor;
use ui::App;

fn main() -> iced::Result {
    let loaded = config::load();
    let app_config = loaded.config;

    if let Some(message) = loaded.warning {
        eprintln!("MusicPlayer: {message}");
    }

    let appearance = app_config.appearance.clone();
    let background = appearance
        .colors
        .background
        .to_iced_color(appearance.background_opacity);
    let text = appearance.colors.text.to_iced_color(1.0);

    let window_settings = window::Settings {
        size: Size::new(
            app_config.window.width as f32,
            app_config.window.height as f32,
        ),
        min_size: Some(Size::new(720.0, 480.0)),
        resizable: app_config.window.resizable,
        transparent: appearance.transparent,
        blur: appearance.blur_enabled && appearance.transparent,
        ..window::Settings::default()
    };

    iced::application(
        move || App::new(app_config.clone()),
        App::update,
        App::view,
    )
    .title("MusicPlayer")
    .theme(Theme::Dark)
    .subscription(App::subscription)
    .style(move |_state, _theme| theme::Style {
        background_color: background,
        text_color: text,
    })
    .window(window_settings)
    .run()
}