macro_rules! session_cmd {
    ($(#[$attr:meta])* $name:ident ( $($arg:ident : $ty:ty),* $(,)? ) -> $ret:ty => |$session:ident| $body:expr) => {
        $(#[$attr])*
        #[tauri::command]
        pub async fn $name<R: tauri::Runtime>(
            app: tauri::AppHandle<R>,
            $($arg: $ty),*
        ) -> Result<$ret, gitgud_core::repo::Error> {
            crate::blocking(app, move |app| {
                let $session = tauri::Manager::state::<gitgud_core::session::Session>(app);
                $body
            })
            .await
        }
    };
}

macro_rules! library_cmd {
    ($name:ident ( $($arg:ident : $ty:ty),* $(,)? ) -> $ret:ty => |$library:ident| $body:expr) => {
        #[tauri::command]
        pub async fn $name<R: tauri::Runtime>(
            app: tauri::AppHandle<R>,
            $($arg: $ty),*
        ) -> Result<$ret, gitgud_core::repo::Error> {
            crate::blocking(app, move |app| {
                let $library = tauri::Manager::state::<gitgud_core::library::LibraryStore>(app);
                $body
            })
            .await
        }
    };
}

pub mod git;
pub mod jobs;
pub mod keeper;
pub mod lfs;
pub mod library;
pub mod media;
pub mod merge;
pub mod repo;
pub mod ssh;
pub mod tools;
pub mod unity;
