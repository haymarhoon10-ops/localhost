use std::collections::HashMap;
use std::time::Instant;

/// Parsed cookie helper
pub fn parse_cookies(cookie_header: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in cookie_header.split(';') {
        let part = part.trim();
        if let Some(pos) = part.find('=') {
            let key = part[..pos].trim().to_string();
            let val = part[pos + 1..].trim().to_string();
            if !key.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

/// Helper to build Set-Cookie response header value
pub fn make_set_cookie(
    name: &str,
    value: &str,
    path: &str,
    http_only: bool,
    max_age_secs: Option<u64>,
) -> String {
    let mut header = format!("{}={}; Path={}; SameSite=Lax", name, value, path);
    if http_only {
        header.push_str("; HttpOnly");
    }
    if let Some(max_age) = max_age_secs {
        header.push_str(&format!("; Max-Age={}", max_age));
    }
    header
}

/// Stateful session representation
#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub visits: usize,
    pub created_at: Instant,
    pub last_accessed: Instant,
    pub data: HashMap<String, String>,
}

impl Session {
    pub fn new(id: &str) -> Self {
        let now = Instant::now();
        Self {
            id: id.to_string(),
            visits: 1,
            created_at: now,
            last_accessed: now,
            data: HashMap::new(),
        }
    }
}

/// In-memory Session Store
#[derive(Debug, Default)]
pub struct SessionStore {
    sessions: HashMap<String, Session>,
    counter: u64,
}

impl SessionStore {
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            counter: 1,
        }
    }

    /// Generate a unique session token
    fn generate_id(&mut self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let c = self.counter;
        self.counter = self.counter.wrapping_add(1);
        format!("{:016x}{:016x}", now, c)
    }

    /// Retrieve an existing session or create a new one
    pub fn get_or_create(&mut self, maybe_id: Option<&str>) -> (String, bool, &mut Session) {
        if let Some(id) = maybe_id {
            if self.sessions.contains_key(id) {
                let session = self.sessions.get_mut(id).unwrap();
                session.visits += 1;
                session.last_accessed = Instant::now();
                return (id.to_string(), false, session);
            }
        }

        let new_id = self.generate_id();
        let session = Session::new(&new_id);
        self.sessions.insert(new_id.clone(), session);
        let s = self.sessions.get_mut(&new_id).unwrap();
        (new_id, true, s)
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.sessions.get_mut(id)
    }

    /// Remove sessions idle for more than `max_idle` seconds
    pub fn cleanup_expired(&mut self, max_idle: std::time::Duration) {
        let now = Instant::now();
        self.sessions
            .retain(|_, s| now.duration_since(s.last_accessed) < max_idle);
    }

    /// Prune expired sessions and limit total capacity to prevent memory leaks
    pub fn prune(&mut self, max_idle: std::time::Duration, max_count: usize) {
        self.cleanup_expired(max_idle);
        if self.sessions.len() > max_count {
            let mut entries: Vec<(String, Instant)> = self
                .sessions
                .iter()
                .map(|(k, s)| (k.clone(), s.last_accessed))
                .collect();
            entries.sort_by_key(|e| e.1);
            let to_remove = self.sessions.len().saturating_sub(max_count);
            for (k, _) in entries.into_iter().take(to_remove) {
                self.sessions.remove(&k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cookies() {
        let header = "session_id=abc123xyz; theme=dark; logged_in=true";
        let cookies = parse_cookies(header);
        assert_eq!(cookies.get("session_id"), Some(&"abc123xyz".to_string()));
        assert_eq!(cookies.get("theme"), Some(&"dark".to_string()));
        assert_eq!(cookies.get("logged_in"), Some(&"true".to_string()));
        assert_eq!(cookies.get("nonexistent"), None);
    }

    #[test]
    fn test_make_set_cookie() {
        let set_cookie = make_set_cookie("sid", "12345", "/", true, Some(3600));
        assert!(set_cookie.contains("sid=12345"));
        assert!(set_cookie.contains("Path=/"));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("Max-Age=3600"));
    }

    #[test]
    fn test_session_creation_and_visits() {
        let mut store = SessionStore::new();

        // New session
        let (id1, is_new1, s1) = store.get_or_create(None);
        assert!(is_new1);
        assert_eq!(s1.visits, 1);

        // Returning visit
        let (id2, is_new2, s2) = store.get_or_create(Some(&id1));
        assert!(!is_new2);
        assert_eq!(id1, id2);
        assert_eq!(s2.visits, 2);

        // Modify session data
        s2.data.insert("user".to_string(), "alice".to_string());

        // Check data preserved on next lookup
        let s = store.get(&id1).unwrap();
        assert_eq!(s.data.get("user"), Some(&"alice".to_string()));
    }

    #[test]
    fn test_session_prune() {
        let mut store = SessionStore::new();
        for _ in 0..10 {
            store.get_or_create(None);
        }
        assert_eq!(store.sessions.len(), 10);
        store.prune(std::time::Duration::from_secs(3600), 5);
        assert_eq!(store.sessions.len(), 5);
    }
}
