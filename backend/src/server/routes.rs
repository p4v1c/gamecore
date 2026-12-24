//! The route table. Each feature declares its own; this names them all.

use axum::{Json, Router, http::StatusCode, middleware, response::IntoResponse};
use serde_json::json;
use tower_http::catch_panic::CatchPanicLayer;

use super::{guard, pages, readiness, websocket};
use crate::{
    App, addons, auth, bezels, bios, controllers, discord, emulators, launch, library, logs, media, packs,
    power, profiles, settings, system, themes, update,
};

pub fn router(app: App) -> Router {
    let routes = Router::new()
        .merge(readiness::routes())
        .merge(websocket::routes())
        .merge(pages::routes())
        .merge(addons::routes())
        .merge(auth::routes())
        .merge(bezels::routes())
        .merge(bios::routes())
        .merge(controllers::routes())
        .merge(discord::routes())
        .merge(emulators::routes())
        .merge(launch::routes())
        .merge(library::routes())
        .merge(logs::routes())
        .merge(media::routes())
        .merge(packs::routes())
        .merge(power::routes())
        .merge(profiles::routes())
        .merge(settings::routes())
        .merge(system::routes())
        .merge(themes::routes())
        .merge(update::routes());
    #[cfg(feature = "fake")]
    let routes = routes.merge(super::dev::routes());

    routes
        .fallback(pages::fallback)
        .method_not_allowed_fallback(pages::fallback)
        .layer(CatchPanicLayer::custom(|_| {
            // The panic itself was written by the hook of `logs::install`.
            let detail = json!({"detail": "GameCore had a problem. Its log says why."});
            (StatusCode::INTERNAL_SERVER_ERROR, Json(detail)).into_response()
        }))
        .layer(middleware::from_fn_with_state(app.clone(), guard::guard))
        .with_state(app)
}
