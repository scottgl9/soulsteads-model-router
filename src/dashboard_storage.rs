//! Owner-session-bound storage reviews on the Router operator console.
use super::*;
use crate::{
    config_store::{Error, Intent},
    settings_storage,
};

const REVIEW_TIME: Duration = Duration::from_secs(300);

pub(super) struct Review {
    ticket: [u8; 32],
    session: [u8; 32],
    expires: Instant,
    confirmation: String,
    intent: Intent,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ticket {
    ticket: String,
}

fn session(console: &Console, headers: &HeaderMap) -> Option<[u8; 32]> {
    cookie_digest(headers)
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
    let mut random = [0u8; 32];
    if getrandom::fill(&mut random).is_err() {
        return outcome(Error::Unavailable);
    }
    let ticket = random
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let ticket_digest = digest(&ticket);
    let Ok(mut review) = console.storage_review.lock() else {
        return outcome(Error::Unavailable);
    };
    *review = Some(Review {
        ticket: ticket_digest,
        session: owner,
        expires: Instant::now() + REVIEW_TIME,
        confirmation: plan.confirmation.clone(),
        intent,
    });
    let console = Arc::downgrade(&console);
    tokio::spawn(async move {
        tokio::time::sleep(REVIEW_TIME).await;
        if let Some(console) = console.upgrade()
            && let Ok(mut review) = console.storage_review.lock()
        {
            review.take_if(|pending| pending.ticket == ticket_digest);
        }
    });
    Json(json!({"ticket":ticket,"plan":plan})).into_response()
}

fn take_review(console: &Console, owner: [u8; 32], ticket: Ticket) -> Result<Review, Error> {
    if ticket.ticket.len() != 64 || !ticket.ticket.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::Invalid);
    }
    let ticket = digest(&ticket.ticket);
    let mut review = console
        .storage_review
        .lock()
        .map_err(|_| Error::Unavailable)?;
    if review
        .as_ref()
        .is_some_and(|pending| Instant::now() >= pending.expires)
    {
        *review = None;
    }
    review
        .take_if(|pending| pending.session == owner && pending.ticket == ticket)
        .ok_or(Error::Conflict)
}

pub(super) fn forget(console: &Console, owner: [u8; 32]) {
    if let Ok(mut review) = console.storage_review.lock() {
        review.take_if(|pending| pending.session == owner);
    }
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
    let review = match take_review(&console, owner, ticket) {
        Ok(review) => review,
        Err(error) => return outcome(error),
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
    match take_review(&console, owner, ticket) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => outcome(error),
    }
}
