//! The program's icon on its window. A macOS app's comes from its bundle, and
//! Wayland takes none from a window.

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper};
use bevy::winit::WINIT_WINDOWS;
use winit::window::Window as Shown;

pub(crate) struct WindowIconPlugin;

impl Plugin for WindowIconPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, give);
    }
}

/// Gives the window the icon once it's made.
fn give(
    made: Query<Entity, (With<PrimaryWindow>, Added<RawHandleWrapper>)>,
    _winit: NonSendMarker,
) {
    let Ok(entity) = made.single() else {
        return;
    };
    let given = WINIT_WINDOWS.with_borrow(|w| w.get_window(entity).map(|w| show(w)));
    if let Some(Err(e)) = given {
        warn!("no icon for the window: {e}");
    }
}

/// From the icon built into the program, which has a drawing for each size.
#[cfg(windows)]
fn show(window: &Shown) -> Result<(), String> {
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    use winit::window::Icon;

    // The number the build script's icon goes by.
    let sized = |size: u32| {
        Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(size, size)))
            .map_err(|e| e.to_string())
    };
    window.set_window_icon(Some(sized(32)?));
    window.set_taskbar_icon(Some(sized(256)?));
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn show(window: &Shown) -> Result<(), String> {
    window.set_window_icon(Some(icon()?));
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn icon() -> Result<winit::window::Icon, String> {
    use bevy::asset::RenderAssetUsages;
    use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};

    let image = Image::from_buffer(
        include_bytes!("../../../packaging/icons/icon-64.png"),
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::MAIN_WORLD,
    )
    .map_err(|e| e.to_string())?;
    let size = image.size();
    let pixels = image.data.ok_or("it has no pixels")?;
    winit::window::Icon::from_rgba(pixels, size.x, size.y).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn show(_: &Shown) -> Result<(), String> {
    Ok(())
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    #[test]
    fn the_icon_can_be_read() {
        super::icon().unwrap();
    }
}
