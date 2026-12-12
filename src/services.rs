//! The model services OpenCode reaches, as the server keeps them for a person: their key for
//! each, sealed under `BURROW_BUBBLE_SECRET_KEY` in the instance's `service-keys` folder, which no
//! Rivet's provider can read; and the service's list of models, asked for with no key and kept
//! for an hour for everyone on the server.
//!
//! A key is opened only to start a Rivet's OpenCode, as that one process's environment, and to
//! ask the service about the key itself. It is never sent back to a device. The person pays the
//! service for what their Rivets use; nothing goes through Rivetsoft.

use crate::auth::Error;
use crate::integrations::Sealer;
use rivet_engine::{SERVICES, Service};
use rivet_team::services::Listed;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// How long a service's list is kept before it's asked for again.
const LIST_LIFE: i64 = 3600;

pub fn parse(id: &str) -> Result<&'static Service, Error> {
    SERVICES.iter().find(|s| s.id == id).ok_or(Error::NotFound)
}

fn key_file(instance: &Path, service: &Service) -> PathBuf {
    instance.join("service-keys").join(service.id)
}

/// Whether the person whose sign-ins are in `signins` has a key for any service.
pub fn any_key(signins: &Path) -> bool {
    signins.parent().is_some_and(|dir| SERVICES.iter().any(|s| key_file(dir, s).is_file()))
}

/// Each service as the Providers page reads it, with whether the person has a key for it. Never
/// the key.
pub fn status(signins: &Path) -> Value {
    json!(SERVICES.iter().filter(|s| s.has_catalog()).map(|s| json!({ "id": s.id, "name": s.name, "key": signins.parent().is_some_and(|dir| key_file(dir, s).is_file()) })).collect::<Vec<_>>())
}

/// One person's keys for the model services.
#[derive(Clone)]
pub struct Keys {
    instance: PathBuf,
    sealer: Option<Sealer>,
}

impl Keys {
    pub fn new(instance: &Path, sealer: Option<Sealer>) -> Keys {
        Keys { instance: instance.to_path_buf(), sealer }
    }

    pub fn has(&self, service: &Service) -> bool {
        key_file(&self.instance, service).is_file()
    }

    /// Why no key can be kept, when the server has no secret to seal one with.
    pub fn off_reason(&self) -> Option<&'static str> {
        self.sealer.is_none().then_some("This server can't keep keys yet. Its owner sets BURROW_BUBBLE_SECRET_KEY to turn that on.")
    }

    /// What a key is sealed with: the instance and the service, so a key copied into another
    /// instance doesn't open there.
    fn label(&self, service: &Service) -> String {
        format!("{}/{}", self.instance.file_name().unwrap_or_default().to_string_lossy(), service.id)
    }

    /// The key, opened. One sealed before keys were tied to their instance opens with the
    /// service alone, and is sealed again for this instance.
    pub fn get(&self, service: &Service) -> Option<String> {
        let sealed = std::fs::read_to_string(key_file(&self.instance, service)).ok()?;
        let sealer = self.sealer.as_ref()?;
        if let Some(key) = sealer.open(&self.label(service), sealed.trim()) {
            return Some(key);
        }
        let key = sealer.open(service.id, sealed.trim())?;
        let _ = self.save(service, &key);
        Some(key)
    }

    pub fn save(&self, service: &Service, key: &str) -> Result<(), Error> {
        let key = key.trim();
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            return Err(Error::BadRequest(format!("That doesn't look like a key. Copy it whole from {}.", service.name)));
        }
        let Some(sealer) = &self.sealer else { return Err(Error::Conflict(self.off_reason().unwrap_or_default().into())) };
        let sealed = sealer.seal(&self.label(service), key).map_err(Error::Internal)?;
        let file = key_file(&self.instance, service);
        crate::store::make_private_dir(&self.instance.join("service-keys")).map_err(Error::Internal)?;
        rivet_team::store::put(&file, &sealed).map_err(|e| Error::Internal(format!("saving the key: {e}")))
    }

    pub fn forget(&self, service: &Service) {
        let _ = std::fs::remove_file(key_file(&self.instance, service));
    }
}

type Kept = Mutex<Option<(i64, Arc<Vec<Listed>>)>>;
static LIST: Kept = Mutex::new(None);

/// A service's models: the list kept, or a new one when it's older than an hour or `fresh` is
/// asked for. A list that can't be had leaves the old one in use. Run it off the async threads.
pub fn list(service: &'static Service, fresh: bool) -> Result<Arc<Vec<Listed>>, String> {
    let now = crate::http::now();
    let kept = LIST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some((at, list)) = &kept
        && !fresh
        && now - at < LIST_LIFE
    {
        return Ok(list.clone());
    }
    // BURROW_BUBBLE_SERVICE_MODELS names a saved copy of the service's list, read in place of asking
    // it: for checks and pictures of the page, which then need no network.
    let body = match std::env::var_os("BURROW_BUBBLE_SERVICE_MODELS") {
        Some(file) => std::fs::read_to_string(file).map_err(|e| format!("The saved list of models couldn't be read: {e}")),
        None => rivet_team::services::fetch(service),
    };
    match body.and_then(|body| rivet_team::services::parse(service, &body)) {
        Ok(list) => {
            let list = Arc::new(list);
            *LIST.lock().unwrap_or_else(|e| e.into_inner()) = Some((now, list.clone()));
            Ok(list)
        }
        Err(e) => kept.map(|(_, list)| list).ok_or(e),
    }
}

/// Puts a list in place of the service's, so checks never ask the network.
#[cfg(test)]
pub fn set_list(list: Vec<Listed>) {
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = Some((crate::http::now(), Arc::new(list)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_kept_sealed_and_only_with_the_servers_secret() {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-service-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let service = &SERVICES[0];
        let secret = "sk-or-v1-0123456789abcdef";
        let none = Keys::new(&dir, None);
        assert!(matches!(none.save(service, secret), Err(Error::Conflict(_))));
        assert!(!none.has(service));
        let keys = Keys::new(&dir, Some(Sealer::new("a long secret for checks")));
        assert!(matches!(keys.save(service, "two words"), Err(Error::BadRequest(_))));
        keys.save(service, &format!(" {secret}\n")).unwrap();
        assert!(keys.has(service) && any_key(&dir.join("signins")));
        let on_disk = std::fs::read_to_string(dir.join("service-keys/openrouter")).unwrap();
        assert!(!on_disk.contains(secret) && !on_disk.contains("0123456789"));
        assert_eq!(keys.get(service).as_deref(), Some(secret));
        assert_eq!(Keys::new(&dir, Some(Sealer::new("another secret entirely"))).get(service), None);
        keys.forget(service);
        assert!(!keys.has(service) && keys.get(service).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_opens_only_in_its_own_instance_and_an_older_one_is_sealed_again() {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-service-instances-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let service = &SERVICES[0];
        let sealer = Sealer::new("a long secret for checks");
        let (ada, kim) = (Keys::new(&dir.join("ada"), Some(sealer.clone())), Keys::new(&dir.join("kim"), Some(sealer.clone())));
        ada.save(service, "sk-ada-sample").unwrap();
        assert_eq!(ada.get(service).as_deref(), Some("sk-ada-sample"));
        std::fs::create_dir_all(dir.join("kim/service-keys")).unwrap();
        std::fs::copy(dir.join("ada/service-keys/openrouter"), dir.join("kim/service-keys/openrouter")).unwrap();
        assert!(kim.has(service));
        assert_eq!(kim.get(service), None, "a key copied into another instance doesn't open there");

        let old = sealer.seal(service.id, "sk-kim-sample").unwrap();
        std::fs::write(dir.join("kim/service-keys/openrouter"), &old).unwrap();
        assert_eq!(kim.get(service).as_deref(), Some("sk-kim-sample"), "a key sealed before still opens");
        let again = std::fs::read_to_string(dir.join("kim/service-keys/openrouter")).unwrap();
        assert_ne!(again.trim(), old, "and is sealed again for its instance");
        assert_eq!(sealer.open(service.id, again.trim()), None);
        assert_eq!(kim.get(service).as_deref(), Some("sk-kim-sample"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
