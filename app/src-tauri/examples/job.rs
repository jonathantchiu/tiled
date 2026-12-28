//! Runs one prompt in one folder through the app's own code, for `engine-test/src/run.ts --app`.
//! Usage: job DATA_FOLDER FOLDER MODEL LEVEL PROMPT. Prints one line of JSON.
//! It allows edits and commands and denies everything else, so use it only in a folder of sample files.
use app_lib::{
    api::Api,
    ask::Kind,
    chat::{Answer, Chat, ChatEvent, Shared, Start},
    engine::{Engine, Paths},
    models::Models,
};
use serde_json::json;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc::unbounded_channel, time::timeout};

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [data, dir, model, level, prompt] = args.as_slice() else { return Err("needs 5 arguments".into()) };
    let home = std::env::home_dir().ok_or("no home folder")?;
    let engine = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries/opencode-aarch64-apple-darwin");
    let data = PathBuf::from(data);
    Models::new(&home).load(model, false).await.map_err(|e| format!("{e:?}"))?;
    let engine = Engine::start(&Paths { data: data.clone(), engine, home }).await?;

    let result = async {
        let level = serde_json::from_value(json!(level)).map_err(|e| e.to_string())?;
        let (out, mut events) = unbounded_channel();
        let start = Start { title: "job".into(), dir: Some(dir.into()), model: model.clone(), level };
        let chat = Chat::start(Api::of(&engine), start, Shared::new(data), out).await?;
        let begin = Instant::now();
        chat.send(prompt).await?;
        let (mut texts, mut asks, mut tools, mut speeds) = (vec![], vec![], vec![], vec![]);
        let (mut changes, mut context) = (vec![], 0);
        let (mut last, mut outcome, mut error) = (String::new(), json!("timeout"), None);
        while let Ok(Some(event)) = timeout(Duration::from_secs(600).saturating_sub(begin.elapsed()), events.recv()).await {
            match event {
                ChatEvent::Text { message, delta } if message == last => texts.last_mut().map(|t: &mut String| *t += &delta).unwrap_or(()),
                ChatEvent::Text { message, delta } => {
                    last = message;
                    texts.push(delta);
                }
                ChatEvent::Ask { ask } => {
                    let answer = if matches!(ask.kind, Kind::Edit | Kind::Command) { Answer::Allow } else { Answer::Deny(None) };
                    let _ = chat.answer(&ask.id, answer.clone()).await;
                    asks.push(json!({ "title": ask.title, "detail": ask.detail, "allowed": answer == Answer::Allow }));
                }
                ChatEvent::ToolStarted { name, input, .. } => tools.push(json!({ "name": name, "input": input })),
                ChatEvent::ToolDone { ok, output, .. } => tools.push(json!({ "ok": ok, "output": output })),
                ChatEvent::Speed { tokens_per_second } => speeds.push(tokens_per_second),
                ChatEvent::Context { used, .. } => context = used,
                ChatEvent::UndoReady { changes: list } => changes = list,
                ChatEvent::Ended { outcome: o, error: e } => {
                    (outcome, error) = (json!(o), e);
                    break;
                }
                _ => {}
            }
        }
        Ok::<_, String>(json!({
            "outcome": outcome, "error": error, "reply": texts.last(), "seconds": begin.elapsed().as_secs_f32(), "steps": speeds.len(),
            "tokensPerSecond": speeds.iter().sum::<f32>() / speeds.len().max(1) as f32, "context": context, "asks": asks, "tools": tools, "changes": changes,
        }))
    }
    .await;
    engine.stop().await;
    println!("{}", result?);
    Ok(())
}
