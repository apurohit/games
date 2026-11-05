use super::views::*;
use super::*;

pub(super) fn html(body: &'static str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (headers, body).into_response()
}

pub(super) fn asset(content_type: &'static str, body: &'static str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (headers, body).into_response()
}

pub(super) async fn player_page() -> Response {
    html(assets::INDEX_HTML)
}

pub(super) async fn app_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::APP_JS)
}

pub(super) async fn style_css() -> Response {
    asset("text/css; charset=utf-8", assets::STYLE_CSS)
}

pub(super) async fn admin_page() -> Response {
    html(assets::ADMIN_HTML)
}

pub(super) async fn admin_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::ADMIN_JS)
}

pub(super) async fn past_games_page(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !auth::is_admin(&app, &headers) {
        return Redirect::to("/admin").into_response();
    }
    html(assets::PAST_GAMES_HTML)
}

pub(super) async fn past_games_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::PAST_GAMES_JS)
}

pub(super) async fn robots_txt() -> Response {
    asset("text/plain; charset=utf-8", assets::ROBOTS_TXT)
}

pub(super) async fn health() -> Response {
    Json(json!({ "ok": true })).into_response()
}

pub(super) async fn meta() -> Json<MetaView> {
    Json(MetaView {
        categories: CATEGORY_ORDER
            .iter()
            .map(|category| CategoryMeta {
                key: category.key(),
                label: category.label(),
            })
            .collect(),
        columns: COLUMNS
            .iter()
            .map(|(letter, lo)| ColumnMeta { letter, lo: *lo })
            .collect(),
    })
}
