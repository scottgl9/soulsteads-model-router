//! Owner-session-bound storage reviews on the Router operator console.
use super::*;
use crate::{
    config_reviews::ReviewError,
    config_store::{Error, Intent},
    settings_storage,
};

pub(super) struct Review {
    confirmation: String,
    intent: Intent,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ticket {
    ticket: uuid::Uuid,
}

fn session(console: &Console, headers: &HeaderMap) -> Option<[u8; 32]> {
    cookie_digest(headers, &console.cookie_name(headers).0)
        .filter(|_| console.signed_in(headers) && !headers.contains_key(header::AUTHORIZATION))
}

fn unauthorized() -> Response {
    problem(
        StatusCode::UNAUTHORIZED,
        "Sign in to manage settings storage.",
    )
}

fn outcome(error: Error) -> Response {
    let status = match error {
        Error::Invalid => StatusCode::BAD_REQUEST,
        Error::Conflict | Error::Incompatible => StatusCode::CONFLICT,
        Error::Unsafe => StatusCode::FORBIDDEN,
        Error::Unavailable | Error::Unconfirmed => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, Json(json!({"error": error.to_string()}))).into_response()
}

pub(super) async fn status(State(console): State<Shared>, headers: HeaderMap) -> Response {
    if session(&console, &headers).is_none() {
        return unauthorized();
    }
    match settings_storage::status(&console.app.path).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => outcome(error),
    }
}

pub(super) async fn preview(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(intent): Json<Intent>,
) -> Response {
    let Some(owner) = session(&console, &headers) else {
        return unauthorized();
    };
    let Ok(_permit) = console.storage_worker.try_acquire() else {
        return outcome(Error::Conflict);
    };
    let plan = match settings_storage::preview(&console.app.path, &intent).await {
        Ok(plan) => plan,
        Err(error) => return outcome(error),
    };
    if session(&console, &headers) != Some(owner) {
        return unauthorized();
    }
    let public = plan.browser_review();
    let review = Review {
        confirmation: plan.confirmation,
        intent,
    };
    let ticket = match console.storage_reviews.issue(owner, review) {
        Ok(ticket) => ticket,
        Err(error) => return review_error(error),
    };
    // An operator can sign out in another tab while preview is awaiting I/O.
    if session(&console, &headers) != Some(owner) {
        forget(&console, owner);
        return unauthorized();
    }
    Json(json!({"ticket":ticket,"plan":public})).into_response()
}

fn review_error(error: ReviewError) -> Response {
    let status = match error {
        ReviewError::Expired => StatusCode::CONFLICT,
        ReviewError::Busy => StatusCode::TOO_MANY_REQUESTS,
        ReviewError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, Json(json!({"error": error.to_string()}))).into_response()
}

pub(super) fn forget(console: &Console, owner: [u8; 32]) {
    let _ = console.storage_reviews.revoke(&owner);
}

pub(super) async fn apply(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(ticket): Json<Ticket>,
) -> Response {
    let Some(owner) = session(&console, &headers) else {
        return unauthorized();
    };
    let Ok(_permit) = console.storage_worker.try_acquire() else {
        return outcome(Error::Conflict);
    };
    let review = match console.storage_reviews.take(&owner, ticket.ticket) {
        Ok(review) => review,
        Err(error) => return review_error(error),
    };
    match settings_storage::apply(&console.app.path, &review.intent, &review.confirmation).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => outcome(error),
    }
}

pub(super) async fn cancel(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(ticket): Json<Ticket>,
) -> Response {
    let Some(owner) = session(&console, &headers) else {
        return unauthorized();
    };
    match console.storage_reviews.take(&owner, ticket.ticket) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => review_error(error),
    }
}
