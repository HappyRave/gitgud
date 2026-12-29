use std::path::PathBuf;

use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides, Config};
use tauri::{Context, Runtime};

/// Hands `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` and `WEBVIEW2_USER_DATA_FOLDER` to WebView2 in
/// code: it ignores both variables when gitgud runs as administrator, as on GitHub's runners.
pub(crate) fn apply<R: Runtime>(mut context: Context<R>) -> Context<R> {
    configure(
        context.config_mut(),
        std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok(),
        std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").map(PathBuf::from),
    );
    context
}

fn configure(config: &mut Config, args: Option<String>, profile: Option<PathBuf>) {
    if let Some(args) = args {
        for window in &mut config.app.windows {
            // Setting any argument drops wry's own, so they are repeated here.
            window.additional_browser_args = Some(format!(
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection {args}"
            ));
        }
    }
    if let Some(profile) = profile {
        config.app.app_directories_override =
            Some(AppDirectoriesOverride::Directories(AppDirectoryOverrides {
                local_data: Some(profile),
                ..Default::default()
            }));
    }
}

#[cfg(test)]
mod tests {
    use tauri::Manager;
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
    use tauri::utils::config::WindowConfig;

    use super::*;

    fn context() -> Context<MockRuntime> {
        let mut context = mock_context(noop_assets());
        context.config_mut().app.windows = vec![WindowConfig::default()];
        context
    }

    #[test]
    fn the_window_gets_the_arguments_and_the_profile_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut context = context();
        configure(
            context.config_mut(),
            Some("--remote-debugging-port=0".into()),
            Some(dir.path().to_owned()),
        );

        let args = context.config().app.windows[0]
            .additional_browser_args
            .clone()
            .unwrap();
        assert!(args.starts_with("--disable-features="), "{args}");
        assert!(args.ends_with(" --remote-debugging-port=0"), "{args}");

        let app = mock_builder().build(context).unwrap();
        assert_eq!(app.path().app_local_data_dir().unwrap(), dir.path());
    }

    #[test]
    fn nothing_changes_without_the_variables() {
        let mut changed = context();
        configure(changed.config_mut(), None, None);
        assert_eq!(changed.config(), context().config());
    }
}
