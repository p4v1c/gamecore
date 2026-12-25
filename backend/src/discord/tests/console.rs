//! A server whose PC starts a Discord made of a thread. The line between them is real, because it is the
//! part that can go wrong.

use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use platform::{
    CloseHint, Launch, Os, Processes, Result as Answer, SavedTree, SpawnError, Tree, fake::Controls,
    roots::Roots,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::broadcast::Receiver;
use tower::ServiceExt;

use crate::{
    App,
    foundation::{Error, RunId, config::Config},
    launch, server,
};

/// How a Discord of a test behaves.
#[derive(Debug, Clone)]
pub struct Script {
    /// Before it calls back. `None`: it never does.
    pub calls_after: Option<Duration>,
    /// What it answers to `show`, and how long it takes to.
    pub says: Vec<&'static str>,
    pub answers_after: Duration,
    pub dies_when_shown: bool,
    /// Its main process ends once it has answered, and one it started lives on.
    pub leaves_a_child: bool,
    /// When its line is cut.
    pub leaves: bool,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            calls_after: Some(Duration::ZERO),
            says: vec!["shown"],
            answers_after: Duration::ZERO,
            dies_when_shown: false,
            leaves_a_child: false,
            leaves: true,
        }
    }
}

#[derive(Default)]
pub struct Program {
    is_alive: AtomicBool,
    pub was_killed: AtomicBool,
    pub port: AtomicUsize,
}

impl Program {
    pub fn is_alive(&self) -> bool {
        self.is_alive.load(Ordering::SeqCst)
    }

    pub fn crash(&self) {
        self.is_alive.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Programs {
    script: Mutex<Script>,
    started: Mutex<Vec<Arc<Program>>>,
    orders: Arc<Mutex<Vec<String>>>,
    launches: Mutex<Vec<Launch>>,
    /// The programs that are not Discord.
    games: Option<Arc<dyn Processes>>,
}

impl Programs {
    fn games(&self) -> &Arc<dyn Processes> {
        self.games.as_ref().unwrap()
    }
}

struct OneTree(Arc<Program>);

impl Processes for Programs {
    fn spawn(&self, launch: Launch) -> Result<Box<dyn Tree>, SpawnError> {
        if !launch.args.iter().any(|word| word == "--discord") {
            return self.games().spawn(launch);
        }
        let variable = |wanted: &str| -> String {
            let found = launch.env.set.iter().find(|(name, _)| name == wanted);
            found.unwrap().1.to_str().unwrap().to_owned()
        };
        let (port, token) = (variable("GAMECORE_DISCORD_PORT"), variable("GAMECORE_DISCORD_TOKEN"));
        let program = Arc::new(Program::default());
        program.is_alive.store(true, Ordering::SeqCst);
        program.port.store(port.parse().unwrap(), Ordering::SeqCst);
        self.started.lock().unwrap().push(program.clone());
        self.launches.lock().unwrap().push(launch);
        let (script, orders, alive) =
            (self.script.lock().unwrap().clone(), self.orders.clone(), program.clone());
        thread::spawn(move || run(&script, &alive, &orders, &format!("127.0.0.1:{port}"), &token));
        Ok(Box::new(OneTree(program)))
    }

    fn reopen(&self, saved: &SavedTree, command: &[OsString]) -> Option<Box<dyn Tree>> {
        self.games().reopen(saved, command)
    }

    fn installed_memory(&self) -> Option<u64> {
        self.games().installed_memory()
    }
}

fn run(script: &Script, program: &Program, orders: &Mutex<Vec<String>>, port: &str, token: &str) {
    let Some(wait) = script.calls_after else { return };
    thread::sleep(wait);
    let Ok(mut line) = TcpStream::connect(port) else { return };
    let mut say = |word: &str| drop(line.write_all(format!("{word}\n").as_bytes()));
    say(token);
    let heard = line.try_clone().unwrap();
    for order in BufReader::new(heard).lines() {
        let Ok(order) = order else { break };
        orders.lock().unwrap().push(order.clone());
        if order == "show" {
            if script.dies_when_shown {
                return program.crash();
            }
            thread::sleep(script.answers_after);
            for word in &script.says {
                drop(line.write_all(format!("{word}\n").as_bytes()));
            }
            if script.leaves_a_child {
                return;
            }
        }
    }
    if script.leaves {
        program.crash();
    }
}

impl Tree for OneTree {
    fn saved(&self) -> SavedTree {
        SavedTree::default()
    }

    fn is_alive(&self) -> Answer<bool> {
        Ok(self.0.is_alive())
    }

    fn suspend(&self) -> Answer<()> {
        panic!("a frozen Discord cuts the call")
    }

    fn resume(&self) -> Answer<()> {
        Ok(())
    }

    fn terminate(&self) -> Answer<()> {
        self.0.was_killed.store(true, Ordering::SeqCst);
        self.0.crash();
        Ok(())
    }

    fn ask_to_close(&self, _how: CloseHint) -> Answer<bool> {
        Ok(false)
    }

    fn process_ids(&self) -> Vec<u32> {
        vec![1]
    }
}

pub struct Console {
    pub app: App,
    pub folder: TempDir,
    programs: Arc<Programs>,
    router: Router,
    events: Mutex<Receiver<Arc<str>>>,
}

/// The first program that is started.
pub const ZELDA: RunId = RunId(1);

impl Console {
    /// Discord switched on, GameCore's browser installed, and a game on the screen.
    pub async fn over_a_game() -> Self {
        let console = Self::without_a_game().await;
        assert_eq!(console.play("zelda").await, ZELDA);
        console.events();
        console
    }

    pub async fn without_a_game() -> Self {
        Self::ready_on(Os::Linux).await
    }

    pub async fn ready_on(system: Os) -> Self {
        let console = Self::on(system);
        console.switch(true).await;
        console.events();
        console
    }

    pub fn new() -> Self {
        Self::on(Os::Linux)
    }

    fn on(system: Os) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        let roots =
            Roots { root: place("program"), data: place("data"), state: place("state"), home: place("home") };
        for path in [&roots.root.join("shell"), &roots.data, &roots.state, &roots.home] {
            std::fs::create_dir_all(path).unwrap();
        }
        std::fs::write(roots.root.join("shell/GameCore"), "").unwrap();
        let mut machine = platform::fake(&roots.data, system);
        let programs = Arc::new(Programs { games: Some(machine.processes), ..Programs::default() });
        machine.processes = programs.clone();
        let app = App::new(roots, Config::from(|_| None, "v1.2.3"), machine);
        app.paths.create_folders().unwrap();
        let tile = |id: &str| json!({"id": id, "kind": "app", "type": "application", "label": id, "path": format!("/bin/{id}")});
        let apps = json!([tile("zelda"), tile("other")]);
        std::fs::write(app.paths.config().join("apps.json"), apps.to_string()).unwrap();
        let events = Mutex::new(app.events.subscribe());
        Self { router: server::router(app.clone()), app, folder, programs, events }
    }

    pub async fn switch(&self, is_enabled: bool) -> Value {
        super::super::screen::set_enabled(&self.app, is_enabled).await.unwrap()
    }

    pub fn script(&self, script: Script) {
        *self.programs.script.lock().unwrap() = script;
    }

    /// Starts one, as its tile does.
    pub async fn play(&self, id: &str) -> RunId {
        let (code, answer) = self.ask("POST", "/api/games/launch", json!({"system_id": id})).await;
        assert_eq!(code, StatusCode::OK, "{answer}");
        self.front().unwrap()
    }

    pub fn front(&self) -> Option<RunId> {
        launch::session(&self.app).front.map(|game| game.session)
    }

    pub fn behind(&self) -> Vec<RunId> {
        launch::session(&self.app).background.iter().map(|game| game.session).collect()
    }

    pub fn pc(&self) -> Arc<Controls> {
        self.app.machine.fake.clone().unwrap()
    }

    /// The windows of the PC answer nobody until what this gives is dropped.
    pub fn hold_windows(&self) -> mpsc::Sender<()> {
        let (release, held) = mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        // As many threads as one family may have.
        for _ in 0..3 {
            let (app, held) = (self.app.clone(), held.clone());
            tokio::spawn(async move {
                let wait = move || {
                    let _ = held.lock().unwrap().recv();
                    Ok::<(), Error>(())
                };
                app.workers.run("windows", Duration::from_secs(10), wait).await
            });
        }
        release
    }

    /// The orders it heard, whichever program did.
    pub fn orders(&self) -> Vec<String> {
        self.programs.orders.lock().unwrap().clone()
    }

    pub fn started(&self) -> Vec<Arc<Program>> {
        self.programs.started.lock().unwrap().clone()
    }

    pub fn with_launch<T>(&self, look: impl FnOnce(&Launch) -> T) -> T {
        look(&self.programs.launches.lock().unwrap()[0])
    }

    /// What the interface was told since the last call.
    pub fn events(&self) -> Vec<Value> {
        let mut events = self.events.lock().unwrap();
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|frame| serde_json::from_str(&frame).unwrap())
            .collect()
    }

    /// `open`, each time it was told since the last look at the events.
    pub fn announced(&self) -> Vec<bool> {
        let events = self.events().into_iter().filter(|event| event["event"] == "discord:state");
        events.map(|event| event["data"]["open"].as_bool().unwrap()).collect()
    }

    pub async fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !is_so(self) {
            assert!(Instant::now() < end, "never happened: {what}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub async fn ask(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:8765");
        let request = request.body(Body::from(body.to_string())).unwrap();
        let (parts, body) = self.router.clone().oneshot(request).await.unwrap().into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        (parts.status, serde_json::from_slice(&body).unwrap())
    }
}
