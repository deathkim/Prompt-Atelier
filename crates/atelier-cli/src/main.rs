//! 화면을 만들기 전에 핵심 기능을 확인하는 명령줄 도구.

use atelier_core::comfy::{Local, release_ollama};
use atelier_core::config::Config;
use atelier_core::model::*;
use atelier_core::profile::Profile;
use atelier_core::store::{Library, find_root};
use atelier_core::{Error, Result, fail, msg, t};
use atelier_core::{analysis, delete, model_info, progress, results};
use std::path::{Path, PathBuf};

/// 이름 있는 선택지와 위치 인자를 나눈다. 값이 없는 선택지는 FLAGS에 적는다.
struct Args {
    words: Vec<String>,
    options: Vec<(String, String)>,
}

const FLAGS: [&str; 2] = ["no-lora", "allow-shared"];

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Result<Args> {
        let mut args = Args {
            words: Vec::new(),
            options: Vec::new(),
        };
        let mut raw = raw;
        while let Some(item) = raw.next() {
            match item.strip_prefix("--") {
                Some(name) if FLAGS.contains(&name) => {
                    args.options.push((name.into(), String::new()))
                }
                Some(name) => {
                    let Some(value) = raw.next() else {
                        return fail(msg!("cli.need_value", name = name));
                    };
                    args.options.push((name.into(), value));
                }
                None => args.words.push(item),
            }
        }
        Ok(args)
    }

    fn word(&self, index: usize, what: &str) -> Result<&str> {
        self.words
            .get(index)
            .map(String::as_str)
            .ok_or_else(|| Error::new(msg!("cli.need_argument", name = t!(what))))
    }

    fn option(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn has(&self, name: &str) -> bool {
        self.options.iter().any(|(n, _)| n == name)
    }

    /// 오타 난 선택지가 조용히 무시되지 않게 한다.
    fn allow(&self, names: &[&str]) -> Result<()> {
        match self
            .options
            .iter()
            .find(|(n, _)| n != "root" && !names.contains(&n.as_str()))
        {
            Some((name, _)) => fail(msg!("cli.bad_option", name = name)),
            None => Ok(()),
        }
    }
}

fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T> {
    value
        .parse()
        .map_err(|_| Error::new(msg!("cli.not_number", name = name, value = value)))
}

const SET_OPTIONS: [&str; 19] = [
    "text",
    "block",
    "on",
    "off",
    "negative",
    "title",
    "profile",
    "model",
    "size",
    "steps",
    "cfg",
    "sampler",
    "scheduler",
    "seed",
    "seed-mode",
    "batch",
    "lora",
    "trigger",
    "no-lora",
];

fn apply(root: &Path, args: &Args, version: &mut Version) -> Result<()> {
    if let Some(id) = args.option("profile") {
        let profile = Profile::load(root, id)?;
        let previous = version
            .settings
            .as_ref()
            .filter(|s| s.family == profile.family)
            .map(|s| s.loras.clone());
        let mut settings = profile.default_settings()?;
        settings.loras = previous.unwrap_or_default();
        version.target = profile.family.to_lowercase();
        version.settings = Some(settings);
    }
    if args.has("lora") && args.has("no-lora") {
        return fail("cli.lora_conflict");
    }
    let mut new_loras = Vec::new();
    for (name, value) in &args.options {
        match name.as_str() {
            "text" => version.positive_override = Some(value.clone()),
            "negative" => version.negative = value.clone(),
            "title" => version.title = value.clone(),
            "block" => {
                let Some((key, text)) = value.split_once('=') else {
                    return fail("cli.block_format");
                };
                let Some(block) = version.blocks.get_mut(key) else {
                    return fail(msg!("cli.no_block", name = key));
                };
                block.edited = Some(text.to_owned());
                // 블록을 고치면 통글 대신 블록을 쓴다
                version.positive_override = None;
            }
            "on" | "off" => {
                let Some(block) = version.blocks.get_mut(value) else {
                    return fail(msg!("cli.no_block", name = value));
                };
                block.enabled = name == "on";
            }
            "lora" => {
                let Some((lora, strength)) = value.rsplit_once(':') else {
                    return fail("cli.lora_format");
                };
                new_loras.push(Lora {
                    name: lora.to_owned(),
                    enabled: true,
                    strength_model: number("lora", strength)?,
                    strength_clip: None,
                    trigger: String::new(),
                });
            }
            "model" | "size" | "steps" | "cfg" | "sampler" | "scheduler" | "seed" | "seed-mode"
            | "batch" | "trigger" | "no-lora" => {}
            _ => {}
        }
    }
    let needs_settings = [
        "model",
        "size",
        "steps",
        "cfg",
        "sampler",
        "scheduler",
        "seed",
        "seed-mode",
        "batch",
        "lora",
        "trigger",
        "no-lora",
    ]
    .iter()
    .any(|n| args.has(n));
    if !needs_settings {
        return Ok(());
    }
    let Some(settings) = version.settings.as_mut() else {
        return fail("cli.need_preset");
    };
    if !new_loras.is_empty() {
        settings.loras = new_loras;
    }
    if args.has("no-lora") {
        settings.loras.clear();
    }
    for (name, value) in &args.options {
        match name.as_str() {
            "model" => settings.model = value.clone(),
            "sampler" => settings.sampler = value.clone(),
            "scheduler" => settings.scheduler = value.clone(),
            "steps" => settings.steps = number(name, value)?,
            "cfg" => settings.cfg = number(name, value)?,
            "batch" => settings.batch_count = number(name, value)?,
            "seed" => {
                settings.seed = number(name, value)?;
                if !args.has("seed-mode") {
                    settings.seed_mode = SeedMode::Fixed;
                }
            }
            "seed-mode" => {
                settings.seed_mode = match value.as_str() {
                    "fixed" => SeedMode::Fixed,
                    "random" => SeedMode::Random,
                    "increment" => SeedMode::Increment,
                    _ => return fail("cli.seed_mode"),
                }
            }
            "size" => {
                let Some((w, h)) = value.split_once('x') else {
                    return fail("cli.size_format");
                };
                settings.width = number(name, w)?;
                settings.height = number(name, h)?;
            }
            "trigger" => {
                let Some((lora, word)) = value.split_once(':') else {
                    return fail("cli.trigger_format");
                };
                let Some(item) = settings.loras.iter_mut().find(|l| l.name == lora) else {
                    return fail(msg!("cli.no_lora", name = lora));
                };
                item.trigger = word.to_owned();
            }
            _ => {}
        }
    }
    Ok(())
}

fn short(text: &str, length: usize) -> String {
    let mut out: String = text.chars().take(length).collect();
    if text.chars().count() > length {
        out.push('…');
    }
    out
}

fn show(work: &Work) {
    println!(
        "{}",
        t!(
            "cli.show.head",
            id = work.id,
            name = format!("{}{}", work.name, if work.favorite { " ♥" } else { "" }),
            tags = work.tags.join(", ")
        )
    );
    for version in &work.versions {
        let mark = if version.id == work.current_version_id {
            ">"
        } else {
            " "
        };
        let rating = version
            .rating
            .map(|r| t!("cli.show.rating", rating = r))
            .unwrap_or_default();
        println!(
            "{mark} {}{rating}  {}",
            version.id,
            atelier_core::history::describe(version)
        );
        println!(
            "    {}",
            t!("cli.show.prompt", text = short(&version.render(), 110))
        );
        if let Some(s) = &version.settings {
            let loras: Vec<String> = s
                .loras
                .iter()
                .filter(|l| l.enabled)
                .map(|l| format!("{} {}", l.name, l.strength_model))
                .collect();
            println!(
                "    {}",
                t!(
                    "cli.show.settings",
                    preset = s.profile,
                    size = format!("{}x{}", s.width, s.height),
                    steps = s.steps,
                    cfg = s.cfg,
                    sampler = format!("{} {}", s.sampler, s.scheduler),
                    loras = if loras.is_empty() {
                        t!("common.none")
                    } else {
                        loras.join(", ")
                    }
                )
            );
        }
        if !version.memo.is_empty() {
            println!("    {}", t!("cli.show.memo", text = version.memo));
        }
        for result in &version.results {
            let seed = result
                .snapshot
                .as_ref()
                .map(|s| t!("cli.show.seed", seed = s.seed))
                .unwrap_or_default();
            let rating = result
                .rating
                .map(|r| t!("cli.show.rating", rating = r))
                .unwrap_or_default();
            let cover = if work.cover().is_some_and(|c| c.id == result.id) {
                t!("cli.show.cover")
            } else {
                String::new()
            };
            println!(
                "      {} [{:?}]{cover}{rating}{seed}  {}",
                result.id, result.status, result.path
            );
        }
    }
}

fn print_report(report: &delete::Report) {
    println!(
        "{}",
        t!("delete.done", works = report.works, images = report.trashed)
    );
    if report.kept > 0 {
        println!("{}", t!("delete.kept", count = report.kept));
    }
    for (name, error) in &report.failed {
        println!("{}", t!("delete.failed", name = name, error = error));
    }
}

fn collect_until_done(
    library: &Library,
    comfy: &Local,
    work: &mut Work,
    config: &Config,
    wait: bool,
    mut socket: Option<progress::Socket>,
) -> Result<()> {
    let mut shown = (String::new(), 0);
    let started = std::time::Instant::now();
    loop {
        let report = results::collect(library, comfy, work, &config.output_root, || ())?;
        for id in &report.linked {
            println!("{}", t!("cli.added", id = id));
        }
        for reason in &report.failed {
            println!("{}", t!("job.failed", reason = reason));
        }
        for error in &report.upscale_failed {
            println!("{}", t!("job.upscale_failed", error = error));
        }
        for id in &report.unknown {
            println!("{}", t!("cli.unknown_job", id = id));
        }
        if let Some(error) = report.unread {
            return Err(error);
        }
        if report.waiting == 0 {
            return Ok(());
        }
        if !wait || started.elapsed().as_secs() > 1800 {
            println!("{}", t!("cli.waiting", count = report.waiting));
            return Ok(());
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while std::time::Instant::now() < until {
            let Some(connection) = socket.as_mut() else {
                std::thread::sleep(std::time::Duration::from_secs(1));
                break;
            };
            match connection.next_text() {
                Ok(Some(text)) => {
                    if let Some(p) = progress::parse_progress(&text)
                        && (p.prompt_id.clone(), p.value) != shown
                    {
                        println!(
                            "{}",
                            t!(
                                "cli.progress",
                                value = p.value,
                                max = p.max,
                                id = &p.prompt_id[..p.prompt_id.len().min(8)]
                            )
                        );
                        shown = (p.prompt_id, p.value);
                    }
                }
                Ok(None) => {}
                Err(_) => socket = None,
            }
        }
    }
}

fn run() -> Result<()> {
    let mut raw = std::env::args().skip(1);
    let Some(command) = raw.next() else {
        println!("{}", t!("cli.help"));
        return Ok(());
    };
    let args = Args::parse(raw)?;
    let root = match args.option("root") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| find_root(&exe))
            .or_else(|| std::env::current_dir().ok().and_then(|d| find_root(&d)))
            .ok_or_else(|| Error::new("cli.no_root"))?,
    };
    let library = Library::new(&root);
    let config = Config::load(&root)?;
    for problem in atelier_core::i18n::load(&root, &config.language) {
        eprintln!("{problem}");
    }
    let migrated = library.migrate_to_flat()?;
    if migrated > 0 {
        eprintln!("{}", t!("app.migrated", count = migrated));
    }
    let load = |index: usize| -> Result<Work> { library.load(args.word(index, "cli.arg.work")?) };

    match command.as_str() {
        "help" | "--help" => println!("{}", t!("cli.help")),
        "new" => {
            args.allow(&["profile", "text"])?;
            let profile = Profile::load(&root, args.option("profile").unwrap_or("krea2-basic"))?;
            let mut work = library.create(args.word(0, "cli.arg.name")?)?;
            let version = &mut work.versions[0];
            version.target = profile.family.to_lowercase();
            version.settings =
                Some(profile.new_work_settings(&atelier_core::config::Config::load(&root)?)?);
            version.positive_override = args.option("text").map(str::to_owned);
            library.save(&mut work)?;
            println!("{}", work.id);
        }
        "list" => {
            args.allow(&[])?;
            let listing = library.list()?;
            let query = args.words.first().map(|q| q.to_lowercase());
            for work in listing.works.iter().filter(|w| {
                query.as_ref().is_none_or(|q| {
                    w.name.to_lowercase().contains(q)
                        || w.tags.iter().any(|t| t.to_lowercase().contains(q))
                        || w.versions
                            .iter()
                            .any(|v| v.render().to_lowercase().contains(q))
                })
            }) {
                println!(
                    "{}",
                    t!(
                        "cli.list.row",
                        id = work.id,
                        name = work.name,
                        versions = work.versions.len(),
                        images = work.results().count()
                    )
                );
            }
            for (path, reason) in listing.broken {
                println!(
                    "{}",
                    t!("gallery.broken", path = path.display(), reason = reason)
                );
            }
        }
        "show" => {
            args.allow(&[])?;
            show(&load(0)?);
        }
        "set" => {
            args.allow(&SET_OPTIONS)?;
            let mut work = load(0)?;
            let version = args.word(1, "cli.arg.version")?.to_owned();
            let target = library.edit_version(&mut work, &version, |v| apply(&root, &args, v))?;
            if target == version {
                println!("{}", t!("cli.set.same", id = target));
            } else {
                println!("{}", t!("cli.set.new", new = target, old = version));
            }
        }
        "cancel" => {
            args.allow(&[])?;
            let comfy = Local::new(&config.comfy_url)?;
            let count = results::cancel_pending(&library, &comfy, args.word(0, "cli.arg.work")?)?;
            println!("{}", t!("job.cancelled", count = count));
        }
        "analyze" => {
            args.allow(&["profile"])?;
            if config.analysis_backend == atelier_core::config::AnalysisBackend::Ollama
                && atelier_core::ollama::ensure(&config)?.is_some()
            {
                println!("{}", t!("app.ollama.started"));
            }
            let profile = args.option("profile").unwrap_or(&config.default_profile);
            let started = std::time::Instant::now();
            let work = analysis::create_work_from_image(
                &library,
                &config,
                Path::new(args.word(0, "cli.arg.image")?),
                profile,
                &mut |stage| println!("{stage}"),
            )?;
            println!("{}", t!("cli.seconds", count = started.elapsed().as_secs()));
            show(&work);
            for warning in &work.versions[0].warnings {
                println!(
                    "{}",
                    t!(
                        "cli.warning",
                        block = warning["block"].as_str().unwrap_or(""),
                        text = warning["message"].as_str().unwrap_or("")
                    )
                );
            }
        }
        "loras" => {
            args.allow(&[])?;
            let profile = Profile::load(&root, args.word(0, "cli.arg.preset")?)?;
            let comfy = Local::new(&config.comfy_url)?;
            let all = comfy.choices("LoraLoaderModelOnly", "lora_name")?;
            let usable: Vec<&String> = all
                .iter()
                .filter(|name| {
                    let base_model = model_info::locate(
                        &config.model_root,
                        model_info::Kind::Lora.folders(),
                        name,
                    )
                    .map_or_else(String::new, |path| model_info::load_info(&path).base_model);
                    profile.accepts_lora(name, &base_model)
                })
                .collect();
            println!(
                "{}",
                t!(
                    "cli.loras.family",
                    family = profile.family,
                    count = usable.len()
                )
            );
            usable.iter().for_each(|n| println!("  {n}"));
            println!(
                "{}",
                t!("cli.loras.others", count = all.len() - usable.len())
            );
        }
        "generate" | "collect" => {
            args.allow(&[])?;
            let mut work = load(0)?;
            let client_id = format!("prompt-atelier-{}", atelier_core::util::random_seed()?);
            let comfy = Local::new(&config.comfy_url)?.with_client_id(client_id.clone());
            // 보내기 전에 접속해야 처음 진행률부터 받는다. 접속에 실패해도 생성은 한다.
            let socket = progress::Socket::connect(&config.comfy_url, &client_id).ok();
            if command == "generate" {
                for name in release_ollama(&config.ollama_url)? {
                    println!("{}", t!("job.ollama_released", name = name));
                }
                let ids = results::submit(
                    &library,
                    &comfy,
                    &work,
                    args.word(1, "cli.arg.version")?,
                    None,
                    None,
                    &[],
                    &config,
                )?;
                println!("{}", t!("cli.queued", count = ids.len()));
            }
            collect_until_done(
                &library,
                &comfy,
                &mut work,
                &config,
                command == "generate",
                socket,
            )?;
        }
        "rate" => {
            args.allow(&["memo"])?;
            let mut work = load(0)?;
            let rating = args
                .words
                .get(2)
                .map(|v| number::<u8>("rating", v))
                .transpose()?;
            library.rate(
                &mut work,
                args.word(1, "cli.arg.target")?,
                rating,
                args.option("memo"),
            )?;
        }
        "cover" => {
            args.allow(&[])?;
            let mut work = load(0)?;
            work.cover_result_id = Some(args.word(1, "cli.arg.result")?.to_owned());
            library.save(&mut work)?;
        }
        "favorite" => {
            args.allow(&[])?;
            let mut work = load(0)?;
            work.favorite = match args.word(1, "cli.arg.on_off")? {
                "on" => true,
                "off" => false,
                _ => return fail(msg!("cli.choose", choices = "on, off")),
            };
            library.save(&mut work)?;
        }
        "tag" => {
            args.allow(&[])?;
            let mut work = load(0)?;
            let tag = args.word(2, "cli.arg.tag")?.trim().to_owned();
            match args.word(1, "cli.arg.add_remove")? {
                "add" if !tag.is_empty() && !work.tags.contains(&tag) => work.tags.push(tag),
                "add" => {}
                "remove" => work.tags.retain(|t| *t != tag),
                _ => return fail(msg!("cli.choose", choices = "add, remove")),
            }
            library.save(&mut work)?;
        }
        "add-result" => {
            args.allow(&[])?;
            let mut work = load(0)?;
            let id = results::add_manual(
                &library,
                &mut work,
                args.word(1, "cli.arg.version")?,
                Path::new(args.word(2, "cli.arg.image")?),
                &config.output_root,
            )?;
            println!("{}", t!("cli.added", id = id));
        }
        "refresh" => {
            args.allow(&[])?;
            let mut work = load(0)?;
            for (id, status) in results::refresh(&library, &mut work, &config.output_root)? {
                let key = match status {
                    Status::Linked => "cli.status.linked",
                    Status::Missing => "cli.status.missing",
                    Status::Trashed => "cli.status.trashed",
                };
                println!("{id} → {}", t!(key));
            }
        }
        "unlink" => {
            args.allow(&[])?;
            results::unlink(&library, &mut load(0)?, args.word(1, "cli.arg.result")?)?;
            println!("{}", t!("cli.unlinked"));
        }
        "delete-result" => {
            args.allow(&["allow-shared"])?;
            results::delete_result(
                &library,
                &mut load(0)?,
                args.word(1, "cli.arg.result")?,
                &config.output_root,
                args.has("allow-shared"),
            )?;
            println!("{}", t!("app.image.trashed"));
        }
        "restore-result" => {
            args.allow(&[])?;
            results::restore_result(&library, &mut load(0)?, args.word(1, "cli.arg.result")?)?;
            println!("{}", t!("app.restored"));
        }
        "duplicate" => {
            args.allow(&[])?;
            let source = load(0)?;
            let copy = library.duplicate(
                &source,
                args.word(1, "cli.arg.version")?,
                args.word(2, "cli.arg.new_name")?,
            )?;
            println!("{}", copy.id);
        }
        "delete-work" => {
            args.allow(&[])?;
            let report = delete::delete_works(&library, &[load(0)?.id], &config.output_root)?;
            print_report(&report);
        }
        "delete-version" => {
            args.allow(&[])?;
            let report = delete::delete_version(
                &library,
                &mut load(0)?,
                args.word(1, "cli.arg.version")?,
                &config.output_root,
            )?;
            print_report(&report);
        }
        other => {
            return fail(msg!(
                "cli.unknown_command",
                command = other,
                help = t!("cli.help")
            ));
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", t!("cli.error", error = error));
            std::process::ExitCode::FAILURE
        }
    }
}
