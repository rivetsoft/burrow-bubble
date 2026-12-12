//! The person's own hand on their board, over the API: a new card, a change to one, a card
//! deleted, each by the card's id, through the same code the window uses (`rivet_team::cards`),
//! so a new card or one handed on is said to its Rivet here as it is there. And the person's
//! time zone, which a device sends so a due day is read on the person's clock, not the server's.
//!
//! Any of the person's devices adds a card, changes one, moves it and gives it to another Rivet,
//! a phone too: those are what the person does all day, and each is a step in the card's
//! history that can be put back. Deleting a card takes its notes and history for good, so like
//! deleting a Rivet or a room it takes a paired computer. [may] says which of these the asking
//! device gets, in the overview, so no window draws a control the server would refuse.
//!
//! The cards themselves are read at `/api/v1/riveting/board` and every change goes out as a
//! `board` event ([`crate::riveting`]). Someone a room is shared with reaches none of this:
//! they read that room's cards through the share, as [guest_card] shows them.

use crate::auth::{Error, Scope, Session};
use crate::http::App;
use crate::riveting::{Place, full, instance};
use axum::Router;
use axum::extract::{Json, Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{patch, post, put};
use rivet_team::card::{Due, Priority};
use rivet_team::cards::CardEdit;
use rivet_team::desk::{Task, TaskState};
use serde_json::{Value, json};

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/riveting/board/cards", post(add_card)).route("/api/v1/riveting/board/cards/{id}", patch(change_card).delete(delete_card)).route("/api/v1/riveting/zone", put(put_zone))
}

/// What this device may do to the person's cards, for the overview: `add` a card, `change`
/// one (its title, notes, priority, due day, Rivet and column), and `delete` one. A server
/// from before the board's API says nothing here, and a window then draws none of them.
pub(crate) fn may(s: &Session) -> Value {
    json!({ "add": true, "change": true, "delete": s.scope == Scope::Full })
}

/// A card as someone a room is shared with sees it: what its face shows. Its notes, its
/// history, who made it and where it came from stay the owner's.
pub(crate) fn guest_card(t: &Task) -> Value {
    json!({ "id": t.id, "title": t.title, "rivet": t.rivet, "state": t.state.name(), "column": t.state.label(), "priority": t.priority.name(), "due": t.due.map(|d| d.text()), "waiting": t.waiting, "moved": if t.moved == 0 { Value::Null } else { json!(t.moved) } })
}

/// A priority by its word in the board's JSON: "" or "none", "low", "high", "urgent".
fn priority_of(v: &Value) -> Result<Priority, Error> {
    v.as_str().and_then(|w| if w.is_empty() { Some(Priority::None) } else { Priority::parse(w) }).ok_or_else(|| Error::BadRequest("A card's priority is low, high, urgent or none.".into()))
}

/// A due day as the board's JSON keeps it; null or "" is none.
fn due_of(v: &Value) -> Result<Option<Due>, Error> {
    match v.as_str() {
        None if v.is_null() => Ok(None),
        Some("") => Ok(None),
        Some(text) => Due::parse(text).map(Some).ok_or_else(|| Error::BadRequest("That due date can't be read. Send it as 2026-12-10, or 2026-12-10 14:00 with a time.".into())),
        None => Err(Error::BadRequest("That due date can't be read. Send it as 2026-12-10, or 2026-12-10 14:00 with a time.".into())),
    }
}

/// The text under `key`, when the body has it. Anything there that isn't text is refused.
fn text_of(body: &Value, key: &str) -> Result<Option<String>, Error> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(Error::BadRequest(format!("Send the card's {key} as text."))),
    }
}

/// Refuses a card's change that wouldn't fit in the person's storage, counting what it sends.
fn has_room(app: &App, s: &Session, body: &Value) -> Result<(), Error> {
    match &s.instance {
        Some(instance) => crate::people::room_for(&app.cloud, instance, body.to_string().len() as u64),
        None => Ok(()),
    }
}

/// A Rivet's name from its name or its id, as the cards keep it.
fn rivet_name(p: &Place, given: &str) -> String {
    p.desk.rivet(given).map(|r| r.name.clone()).unwrap_or_else(|| given.to_string())
}

/// New Card: `title` and `rivet` (a Rivet's id or name), and when the card has them `priority`,
/// `due` and `notes`. The card goes in To do and its Rivet is told of it in its chat, as the
/// person's message, which starts its turn. Answers with the card.
async fn add_card(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let (s, i) = instance(&app, &headers).await?;
    has_room(&app, &s, &body)?;
    let new = CardEdit {
        title: text_of(&body, "title")?.unwrap_or_default(),
        rivet: text_of(&body, "rivet")?.unwrap_or_default(),
        priority: body.get("priority").map(priority_of).transpose()?.unwrap_or_default(),
        due: body.get("due").map(due_of).transpose()?.flatten(),
        notes: text_of(&body, "notes")?.unwrap_or_default(),
    };
    let v = i
        .call(move |p, pick| {
            let new = CardEdit { rivet: rivet_name(p, &new.rivet), ..new };
            let made = p.team.give_card(&mut p.desk, &new, pick);
            p.save();
            let id = made.map_err(Error::BadRequest)?;
            Ok(json!({ "id": id, "card": p.desk.card(&id).map(Task::json) }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// Changes a card: any of `title`, `notes`, `priority`, `due` (null takes it off), `rivet`
/// (gives the card to that Rivet, who is told in its chat while the card is open) and `state`
/// (moves it to that column). All of it is read before any of it is done, so a request that
/// can't be read changes nothing. Answers with the card as it is now.
async fn change_card(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (s, i) = instance(&app, &headers).await?;
    has_room(&app, &s, &body)?;
    let (title, notes, rivet) = (text_of(&body, "title")?, text_of(&body, "notes")?, text_of(&body, "rivet")?);
    let priority = body.get("priority").map(priority_of).transpose()?;
    let due = body.get("due").map(due_of).transpose()?;
    let state = match text_of(&body, "state")? {
        Some(word) => Some(TaskState::ALL.into_iter().find(|s| s.name() == word).ok_or_else(|| Error::BadRequest("A card's column is todo, working, needs or done.".into()))?),
        None => None,
    };
    Ok(Json(
        i.call(move |p, pick| {
            let card = p.desk.card(&id).ok_or(Error::NotFound)?;
            let mut edit = CardEdit::of(card);
            let had = card.rivet.clone();
            let rivet = rivet.map(|r| rivet_name(p, &r)).filter(|r| *r != had);
            if let Some(name) = &rivet
                && !p.desk.visible().any(|r| r.name == *name)
            {
                return Err(Error::BadRequest("Choose a Rivet for the card.".into()));
            }
            (edit.title, edit.notes, edit.priority, edit.due) = (title.unwrap_or(edit.title), notes.unwrap_or(edit.notes), priority.unwrap_or(edit.priority), due.unwrap_or(edit.due));
            p.desk.edit_card(&id, &edit).map_err(Error::BadRequest)?;
            if let Some(to) = state {
                p.desk.move_card(&id, to);
            }
            // The card is the Rivet's from here even when it can't be told, as in the window.
            let told = rivet.map_or(Ok(false), |name| p.team.hand_card(&mut p.desk, &id, &name, pick));
            p.save();
            told.map_err(Error::Conflict)?;
            Ok(json!({ "card": p.desk.card(&id).map(Task::json) }))
        })
        .await?,
    ))
}

/// Takes a card off the board for good, with its notes and history.
async fn delete_card(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "delete a card")?;
    i.call(move |p, _| {
        p.desk.delete_card(&id).ok_or(Error::NotFound)?;
        p.save();
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The person's time zone (`zone`, by its IANA name), and how they tell the time (`hours`, 12
/// or 24, when the device says), as the device they hold says it.
async fn put_zone(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let zone = body["zone"].as_str().unwrap_or_default().trim().to_string();
    let hours = body["hours"].as_u64();
    i.call(move |p, _| {
        p.set_zone(&zone)?;
        hours.map_or(Ok(()), |h| p.set_hours(h)).map(|()| Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use crate::riveting::tests::{fake_claude, follow, follow_at, owner, rivet, room, until};
    use serde_json::{Value, json};

    const CARDS: &str = "/api/v1/riveting/board/cards";

    fn phone(addr: &str, a: &[(&str, &str)]) -> String {
        let p = call(addr, "POST", "/api/v1/pairings", a, Some(json!({ "kind": "phone" }))).2;
        bearer(&call(addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2["token"])
    }

    fn board(addr: &str, a: &[(&str, &str)]) -> Vec<Value> {
        call(addr, "GET", "/api/v1/riveting/board", a, None).2["tasks"].as_array().cloned().unwrap_or_default()
    }

    fn lines(addr: &str, a: &[(&str, &str)], conv: &str) -> Vec<Value> {
        call(addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines"), a, None).2["lines"].as_array().into_iter().flatten().map(|l| l["line"].clone()).collect()
    }

    #[test]
    fn the_person_adds_changes_moves_gives_and_deletes_a_card_and_every_device_hears() {
        let (addr, code, data) = start_in("board-cards");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it.");
        let (nova, kai) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"));
        let pixel = phone(&addr, &a);
        let ph = [("Authorization", pixel.as_str())];
        let mut heard = follow(&addr, &pixel, None);

        // New Card, from the computer: in To do, the person's, and said to its Rivet in its chat.
        let (s, _, made) = call(&addr, "POST", CARDS, &a, Some(json!({ "title": "  Order   the cake ", "rivet": nova, "priority": "high", "due": "2026-12-10 14:00", "notes": "No nuts.\n" })));
        assert_eq!(s, 201, "{made}");
        let id = made["id"].as_str().unwrap().to_string();
        let card = &made["card"];
        assert_eq!(
            (&card["title"], &card["rivet"], &card["state"], &card["priority"], &card["due"], &card["notes"], &card["by"], &card["line"]),
            (&json!("Order the cake"), &json!("Nova"), &json!("todo"), &json!("high"), &json!("2026-12-10 14:00"), &json!("No nuts."), &json!({ "who": "person" }), &json!(0))
        );
        assert_eq!(card["conv"], format!("chat:{nova}").as_str());
        let said = lines(&addr, &a, &format!("chat:{nova}"));
        let me = call(&addr, "GET", "/api/v1/riveting", &a, None).2["me"].clone();
        assert!(said[0]["speaker"] == me && said[0]["text"].as_str().unwrap().starts_with("New card on the board for you: Order the cake\nPriority: high\nDue: "), "{}", said[0]);
        // The phone hears the card itself, with no reload.
        let events = until(&mut heard, |e| e["type"] == "board");
        let event = &events.last().unwrap().1;
        assert_eq!((event["cards"][0]["id"].as_str(), event["cards"][0]["title"].as_str(), event["gone"].as_array().map(Vec::len)), (Some(id.as_str()), Some("Order the cake"), Some(0)), "{event}");
        until(&mut heard, |e| e["type"] == "idle");

        // The phone changes it and moves it: each change a step in the card's history.
        let at = format!("{CARDS}/{id}");
        let (s, _, changed) = call(&addr, "PATCH", &at, &ph, Some(json!({ "title": "Order the chocolate cake", "notes": "No nuts.\nPick up Friday.", "priority": "urgent", "due": null, "state": "working" })));
        assert_eq!(s, 200, "{changed}");
        let card = &changed["card"];
        assert_eq!((&card["title"], &card["notes"], &card["priority"], &card["due"], &card["state"], &card["column"]), (&json!("Order the chocolate cake"), &json!("No nuts.\nPick up Friday."), &json!("urgent"), &Value::Null, &json!("working"), &json!("Working")));
        let what: Vec<&str> = card["history"].as_array().unwrap().iter().map(|s| s["what"].as_str().unwrap()).collect();
        assert_eq!(what, ["title", "priority:urgent", "due:", "notes", ""]);
        assert!(card["history"].as_array().unwrap().iter().all(|s| s["by"] == json!({ "who": "person" })), "{card}");
        let events = until(&mut heard, |e| e["type"] == "board");
        assert_eq!(events.last().unwrap().1["cards"][0]["state"], "working");
        // Sending what is there changes nothing, and says nothing.
        assert_eq!(call(&addr, "PATCH", &at, &ph, Some(json!({ "title": "Order the chocolate cake", "state": "working" }))).0, 200);

        // Given to Kai, by name or by id: Kai is told in its own chat, and the card stays where it came from.
        let (s, _, given) = call(&addr, "PATCH", &at, &ph, Some(json!({ "rivet": kai })));
        assert_eq!((s, &given["card"]["rivet"], given["card"]["history"].as_array().unwrap().last().unwrap()["what"].as_str()), (200, &json!("Kai"), Some("rivet:Kai")), "{given}");
        let told = lines(&addr, &a, &format!("chat:{kai}"));
        assert!(told[0]["text"].as_str().unwrap().starts_with("This card on the board is yours now: Order the chocolate cake"), "{}", told[0]);
        let events = until(&mut heard, |e| e["type"] == "board");
        assert_eq!(events.last().unwrap().1["cards"][0]["rivet"], "Kai", "the next board event is the hand-over, so the unchanged request sent none");
        assert_eq!(call(&addr, "PATCH", &at, &a, Some(json!({ "rivet": "Kai" }))).0, 200, "it has the card already");
        assert_eq!(lines(&addr, &a, &format!("chat:{kai}")).iter().filter(|l| l["speaker"] == me).count(), 1, "and isn't told twice");

        // A phone adds a card too. Each device is told what it may do, and a phone can't delete.
        let (s, _, second) = call(&addr, "POST", CARDS, &ph, Some(json!({ "title": "Book the table", "rivet": "Kai" })));
        assert_eq!((s, &second["card"]["priority"], &second["card"]["due"]), (201, &json!(""), &Value::Null), "{second}");
        let may = |w: &[(&str, &str)]| call(&addr, "GET", "/api/v1/riveting", w, None).2["board"].clone();
        assert_eq!((may(&a), may(&ph)), (json!({ "add": true, "change": true, "delete": true }), json!({ "add": true, "change": true, "delete": false })));
        let (s, _, no) = call(&addr, "DELETE", &at, &ph, None);
        assert_eq!((s, no["error"].as_str()), (403, Some("Only a paired computer can delete a card.")));
        assert_eq!(board(&addr, &a).len(), 2);

        // The computer deletes it: gone from the board, and every device hears which.
        assert_eq!(call(&addr, "DELETE", &at, &a, None).0, 204);
        let events = until(&mut heard, |e| e["type"] == "board" && e["gone"].as_array().is_some_and(|g| !g.is_empty()));
        assert_eq!(events.last().unwrap().1["gone"], json!([{ "id": id, "conv": format!("chat:{nova}") }]));
        assert_eq!(board(&addr, &a).iter().map(|t| t["title"].as_str().unwrap()).collect::<Vec<_>>(), ["Book the table"]);
        assert_eq!(call(&addr, "DELETE", &at, &a, None).0, 404, "it is gone");
        assert_eq!(call(&addr, "PATCH", &at, &a, Some(json!({ "state": "done" }))).0, 404);

        // The cards are kept in the desktop's own file.
        let file = std::fs::read_to_string(std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path().join("riveting/tasks")).unwrap();
        assert!(file.contains("Book the table") && !file.contains("chocolate"), "{file}");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_request_that_cant_be_read_changes_nothing_and_no_one_else_reaches_a_card() {
        let (addr, code, data) = start_in("board-refusals");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it.");
        let (nova, kai) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"));
        let trip = room(&addr, &aaron, "Trip", &[&nova, &kai]);
        let (s, _, made) = call(&addr, "POST", CARDS, &a, Some(json!({ "title": "Order the cake", "rivet": "Nova", "notes": "No nuts." })));
        assert_eq!(s, 201, "{made}");
        let at = format!("{CARDS}/{}", made["id"].as_str().unwrap());
        let before = board(&addr, &a);

        // What can't be read is refused with a sentence, whole: nothing beside it is changed.
        for (body, why) in [
            (json!({ "rivet": "Nova" }), "A card needs a title."),
            (json!({ "title": "   ", "rivet": "Nova" }), "A card needs a title."),
            (json!({ "title": "Fold the napkins" }), "Choose a Rivet for the card."),
            (json!({ "title": "Fold the napkins", "rivet": "Davis" }), "Choose a Rivet for the card."),
            (json!({ "title": "Fold the napkins", "rivet": "Nova", "priority": "soon" }), "A card's priority is low, high, urgent or none."),
            (json!({ "title": "Fold the napkins", "rivet": "Nova", "due": "next week" }), "That due date can't be read. Send it as 2026-12-10, or 2026-12-10 14:00 with a time."),
            (json!({ "title": 7, "rivet": "Nova" }), "Send the card's title as text."),
            (json!({ "title": "x".repeat(200), "rivet": "Nova" }), "A card's title can be 80 characters at most."),
        ] {
            let (s, _, no) = call(&addr, "POST", CARDS, &a, Some(body.clone()));
            assert_eq!((s, no["error"].as_str()), (400, Some(why)), "{body}");
        }
        for (body, why) in [
            (json!({ "title": "Better", "state": "later" }), "A card's column is todo, working, needs or done."),
            (json!({ "notes": "More.", "priority": 3 }), "A card's priority is low, high, urgent or none."),
            (json!({ "state": "done", "due": "Friday" }), "That due date can't be read. Send it as 2026-12-10, or 2026-12-10 14:00 with a time."),
            (json!({ "state": "done", "due": 12 }), "That due date can't be read. Send it as 2026-12-10, or 2026-12-10 14:00 with a time."),
            (json!({ "state": "done", "rivet": "Davis" }), "Choose a Rivet for the card."),
            (json!({ "state": "done", "title": "" }), "A card needs a title."),
            (json!({ "notes": ["a"] }), "Send the card's notes as text."),
        ] {
            let (s, _, no) = call(&addr, "PATCH", &at, &a, Some(body.clone()));
            assert_eq!((s, no["error"].as_str()), (400, Some(why)), "{body}");
        }
        assert_eq!(board(&addr, &a), before, "none of those changed the card or added one");
        assert_eq!(call(&addr, "PATCH", &format!("{CARDS}/nope"), &a, Some(json!({ "state": "done" }))).0, 404);
        assert_eq!(call(&addr, "PATCH", &format!("{CARDS}/..%2F..%2Ftasks"), &a, Some(json!({ "state": "done" }))).0, 404);
        assert_eq!(call(&addr, "DELETE", &format!("{CARDS}/0000000000"), &a, None).0, 404);

        // Sam, a guest of Trip who may talk in it; Lee, a teammate with Rivets of their own; an
        // agent let in at /mcp; and no one at all.
        let invite = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "edit", "board": true, "name": "Sam" }))).2;
        let sam = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Sam", "device": "Phone" }))).2["token"]);
        let team = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Lee" }))).2;
        let lee = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": team["code"], "name": "Lee", "device": "Laptop" }))).2["token"]);
        let (s, _, agent) = call(&addr, "POST", "/api/v1/agents", &a, Some(json!({ "name": "Claude", "rights": ["notes:read", "notes:change"] })));
        assert_eq!(s, 201, "{agent}");
        let agent = format!("Bearer {}", agent["token"].as_str().unwrap());
        for (who, token, want) in [("guest", sam.as_str(), &[403u16, 404][..]), ("teammate", lee.as_str(), &[400, 404][..]), ("agent", agent.as_str(), &[401][..]), ("no one", "", &[401][..])] {
            let w: Vec<(&str, &str)> = if token.is_empty() { Vec::new() } else { vec![("Authorization", token)] };
            let tried = [
                call(&addr, "POST", CARDS, &w, Some(json!({ "title": "Mine now", "rivet": "Nova" }))).0,
                call(&addr, "PATCH", &at, &w, Some(json!({ "title": "Mine now", "state": "done" }))).0,
                call(&addr, "DELETE", &at, &w, None).0,
                call(&addr, "PUT", "/api/v1/riveting/zone", &w, Some(json!({ "zone": "Nowhere/At_All" }))).0,
            ];
            assert!(tried.iter().all(|s| want.contains(s)), "{who}: {tried:?}");
            let seen = call(&addr, "GET", "/api/v1/riveting/board", &w, None).2;
            assert!(!seen.to_string().contains("Order the cake") && !seen.to_string().contains("No nuts"), "{who} reads none of Aaron's cards: {seen}");
        }
        assert_eq!(board(&addr, &a), before, "and Aaron's board is as it was");
        // Lee's own board is Lee's: a card added there is not Aaron's.
        let l = [("Authorization", lee.as_str())];
        let ada = rivet(&addr, &lee, "Ada");
        assert_eq!(call(&addr, "POST", CARDS, &l, Some(json!({ "title": "Lee's own", "rivet": ada }))).0, 201);
        assert_eq!((board(&addr, &l).len(), board(&addr, &a).len()), (1, 1));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn due_tomorrow_from_a_rivet_is_tomorrow_where_the_person_is() {
        let (addr, code, data) = start_in("board-zone");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it.\n```tasks\ntodo Nova: Pack the bags | due tomorrow\n```");
        let nova = rivet(&addr, &aaron, "Nova");
        let zone = |w: &[(&str, &str)], z: Value| call(&addr, "PUT", "/api/v1/riveting/zone", w, Some(json!({ "zone": z })));
        let said = || call(&addr, "GET", "/api/v1/riveting", &a, None).2["zone"].clone();
        assert_eq!(said(), Value::Null, "until a device says, the server's own zone is used");
        for bad in [json!("Mars/Olympus_Mons"), json!(""), json!(7), json!("../../etc/passwd")] {
            let (s, _, no) = zone(&a, bad.clone());
            assert_eq!((s, no["error"].as_str()), (400, Some("That isn't a time zone this server knows. Send one by its name, such as America/New_York.")), "{bad}");
        }
        assert_eq!(said(), Value::Null);
        // The phone is where the person is: 14 hours ahead of UTC, the furthest ahead there is.
        let pixel = phone(&addr, &a);
        assert_eq!(zone(&[("Authorization", pixel.as_str())], json!("Pacific/Kiritimati")).0, 204);
        assert_eq!(said(), "Pacific/Kiritimati");
        let kept = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path().join("zone");
        assert_eq!(std::fs::read_to_string(&kept).unwrap().trim(), "Pacific/Kiritimati", "beside the Riveting folder, so it stays when the Rivets move");

        let tomorrow = |z: &str| (rivet_team::card::Clock::in_zone(crate::http::now() as u64, z).today() + chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
        let mut heard = follow(&addr, &aaron, None);
        let before = tomorrow("Pacific/Kiritimati");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/chat:{nova}/messages"), &a, Some(json!({ "text": "Get ready for the trip." }))).0, 202);
        let events = until(&mut heard, |e| e["type"] == "board");
        let after = tomorrow("Pacific/Kiritimati");
        let card = &events.last().unwrap().1["cards"][0];
        assert_eq!((card["title"].as_str(), card["by"]["name"].as_str()), (Some("Pack the bags"), Some("Nova")), "a Rivet's block is a board event too: {card}");
        let due = card["due"].as_str().unwrap().to_string();
        assert!(due == before || due == after, "{due} is the person's tomorrow, {before}");
        // Twelve hours behind UTC is never the same day as fourteen ahead, whenever this runs.
        assert_ne!(due, tomorrow("Etc/GMT+12"), "and not tomorrow somewhere a day behind them");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_guest_sees_a_cards_face_and_never_its_notes_or_history() {
        let (addr, code, data) = start_in("board-guest");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "Looking.\n```tasks\nneeds you: Book the hotel | Which card do I pay the deposit with?\n```");
        let (nova, kai) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"));
        let trip = room(&addr, &aaron, "Trip", &[&nova, &kai]);
        let mut mine = follow(&addr, &aaron, None);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/room:{trip}/messages"), &a, Some(json!({ "text": "@Nova go" }))).0, 202);
        until(&mut mine, |e| e["type"] == "idle");
        let hotel = board(&addr, &a)[0]["id"].as_str().unwrap().to_string();
        // Aaron's own notes on the room's card, and a card of his own outside the room.
        let (s, _, noted) = call(&addr, "PATCH", &format!("{CARDS}/{hotel}"), &a, Some(json!({ "notes": "Budget secret: 600 a night.", "priority": "urgent", "due": "2026-12-10" })));
        assert_eq!((s, noted["card"]["history"].as_array().map(Vec::len)), (200, Some(3)), "{noted}");
        let (s, _, own) = call(&addr, "POST", CARDS, &a, Some(json!({ "title": "Private errand", "rivet": "Kai", "notes": "Nobody's business." })));
        assert_eq!(s, 201);
        until(&mut mine, |e| e["type"] == "idle" && e["conv"] == format!("chat:{kai}").as_str());

        let invite = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "edit", "board": true, "name": "Sam" }))).2;
        let sam = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Sam", "device": "Phone" }))).2["token"]);
        let sa = [("Authorization", sam.as_str())];
        let share = call(&addr, "GET", "/api/v1/shared-rooms", &sa, None).2["rooms"][0]["share"].as_str().unwrap().to_string();
        let at = format!("/api/v1/shared-rooms/{share}/board");
        let (s, _, b) = call(&addr, "GET", &at, &sa, None);
        assert_eq!(s, 200, "{b}");
        let moved = b["tasks"][0]["moved"].clone();
        assert!(moved.as_u64().is_some_and(|t| t > 0), "{b}");
        assert_eq!(b["tasks"], json!([{ "id": hotel, "title": "Book the hotel", "rivet": "Nova", "state": "needs", "column": "Needs you", "priority": "urgent", "due": "2026-12-10", "waiting": "Which card do I pay the deposit with?", "moved": moved }]), "the room's card only, as its face shows it");
        // The note's words, not a bare "600" or "secret": a timestamp or an id can contain those.
        for kept in ["Budget secret", "600 a night", "\"notes\"", "\"history\"", "Private errand", "Nobody's business", "\"by\"", "\"line\"", "\"made\""] {
            assert!(!b.to_string().contains(kept), "a guest never gets {kept}: {b}");
        }

        // Sam's stream says only that the room's cards changed; a change outside the room says nothing.
        let mut theirs = follow_at(&addr, &sam, &format!("/api/v1/shared-rooms/{share}/events"), None);
        assert_eq!(call(&addr, "PATCH", &format!("{CARDS}/{}", own["id"].as_str().unwrap()), &a, Some(json!({ "notes": "Still nobody's business.", "state": "working" }))).0, 200);
        assert_eq!(call(&addr, "PATCH", &format!("{CARDS}/{hotel}"), &a, Some(json!({ "notes": "Budget secret: 700 now.", "priority": "high" }))).0, 200);
        let events = until(&mut theirs, |e| e["type"] == "board");
        assert_eq!(events.iter().map(|(_, e)| e.clone()).collect::<Vec<_>>(), [json!({ "type": "board", "conv": format!("share:{share}") })], "one event, with no card in it");
        assert_eq!(call(&addr, "GET", &at, &sa, None).2["tasks"][0]["priority"], "high", "and the board read again has the change");

        // A card Sam adds says Sam made it, on Aaron's board; Sam can't change or delete any card.
        assert_eq!(call(&addr, "POST", &at, &sa, Some(json!({ "title": "Find a dinner place", "rivet": "Kai" }))).0, 201);
        let cards = board(&addr, &a);
        let dinner = cards.iter().find(|t| t["title"] == "Find a dinner place").unwrap();
        assert_eq!((&dinner["by"], dinner["conv"].as_str()), (&json!({ "who": "guest", "name": "Sam" }), Some(format!("room:{trip}").as_str())));
        let events = until(&mut theirs, |e| e["type"] == "board");
        assert_eq!(events.len(), 1, "Sam hears the card they added: {events:?}");
        for (method, path) in [("PATCH", format!("{at}/{hotel}")), ("DELETE", format!("{at}/{hotel}")), ("PATCH", format!("{at}/cards/{hotel}")), ("PATCH", format!("{CARDS}/{hotel}")), ("DELETE", format!("{CARDS}/{hotel}"))] {
            let s = call(&addr, method, &path, &sa, Some(json!({ "state": "done", "notes": "Sam was here" }))).0;
            assert!(matches!(s, 403..=405), "{method} {path}: {s}");
        }
        assert!(!board(&addr, &a).iter().any(|t| t.to_string().contains("Sam was here")));

        // When Aaron stops showing the board, the guest's read is refused, whatever its stream said.
        let id = call(&addr, "GET", "/api/v1/shares", &a, None).2["mine"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({ "board": false }))).0, 204);
        assert_eq!(call(&addr, "GET", &at, &sa, None).0, 404);
        let _ = std::fs::remove_dir_all(&data);
    }
}
