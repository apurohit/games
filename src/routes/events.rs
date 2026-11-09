use std::convert::Infallible;

use axum::response::sse::{Event, KeepAlive, Sse};
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use super::*;

pub(super) async fn events(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let ip = auth::client_ip(&headers, addr, app.config.trust_proxy);
    if !auth::is_admin(&app, &headers)
        && auth::require_player_key(&app, &headers, &sid, &ip).is_err()
    {
        return Err(ApiError::unauth());
    }

    let receiver = app.events.subscribe();
    let stream = BroadcastStream::new(receiver).filter_map(|message| match message {
        Ok(()) | Err(BroadcastStreamRecvError::Lagged(_)) => {
            Some(Ok(Event::default().event("state").data("1")))
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}
