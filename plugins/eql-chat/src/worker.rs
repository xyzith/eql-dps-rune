use std::sync::Mutex;

use crate::chat::Chat;
use crate::translate::{translate, Engine};

/// Translates one queued job without holding the chat lock while the model runs.
/// Returns false when nothing was queued.
pub fn step(chat: &Mutex<Chat>, engine: &dyn Engine) -> bool {
    let Some(job) = chat.lock().ok().and_then(|mut chat| chat.next_job()) else {
        return false;
    };
    let result = translate(engine, &job.text, job.direction, &job.context);
    if let Ok(mut chat) = chat.lock() {
        chat.finish(&job, result);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translate::tests::Scripted;
    use eql_log::hub::LogPlugin;

    #[test]
    fn step_runs_the_queue_and_stops_when_empty() {
        let chat = Mutex::new(Chat::new());
        chat.lock().unwrap().lines(&["[Mon Oct 26 00:00:01 2026] Mirel tells the guild, 'good job all'".to_string()]);
        let engine = Scripted::new(&[Ok("大家辛苦了")]);
        assert!(step(&chat, &engine));
        assert!(!step(&chat, &engine));
        let snap = chat.lock().unwrap().snapshot();
        assert_eq!(snap.rows[0].translated.as_deref(), Some("大家辛苦了"));
    }
}
