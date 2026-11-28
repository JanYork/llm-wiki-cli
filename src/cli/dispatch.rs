fn run(mut cli: Cli) -> Result<Value> {
    let cwd = env::current_dir()?;
    if cli.shared_wiki.is_none() && cli.selected_space.is_none() && cli.scope==Scope::Project && supports_space(&cli.command){cli.selected_space=crate::replica::project_binding(&cwd)?;}
    let selected_changeset = cli.changeset.clone();
    let local_space = if matches!(&cli.command,Command::Cloud {..} | Command::Recovery {..}) {None} else {cli.selected_space.as_deref()};
    let _space_selection = if let Some(space) = local_space {
        if cli.scope != Scope::Project {
            return Err(AppError::new("space_scope_conflict", "--space requires project scope"));
        }
        if !supports_space(&cli.command) {
            return Err(AppError::new("space_not_supported", "this command does not operate on a joined core memory space"));
        }
        Some(crate::scope::select_space(Some(crate::replica::selected_database(space)?)))
    } else { None };

    let shared_read = cli.shared_wiki.is_some();
    if (shared_read || matches!(&cli.command, Command::Worktree { .. })) && cli.scope != Scope::Project {
        return Err(AppError::new("scope_not_supported", "worktree operations require project scope"));
    }
    let shared_database = if let Some(owner) = cli.shared_wiki.as_deref()
        && !matches!(&cli.command, Command::Worktree { .. })
    {
        if !supports_shared_read(&cli.command) {
            return Err(AppError::new("shared_wiki_read_only", "--shared-wiki supports only unrecorded Wiki queries and CodeGraph inspection"));
        }
        Some(crate::worktree::Family::verify(&cwd, owner)?.shared_database()?)
    } else { None };
    let _shared_selection = shared_database.as_ref().map(|path| crate::scope::select_space(Some(path.clone())));
    let open_query = |path: &StorePath| {
        if shared_read {
            // This reader cannot migrate or create SQLite sidecars.
            Store::open_worktree_snapshot(&path.path)
        } else {
            Store::open_for_read(scope_name(path.scope), &path.path)
        }
    };

    if !shared_read && !matches!(
        &cli.command,
        Command::Serve { .. }
            | Command::Server { .. }
            | Command::Login { .. }
            | Command::Logout { .. }
            | Command::Space { .. }
            | Command::Cloud { .. }
            | Command::Recovery { .. }
            | Command::Config { command:ConfigCommand::Team {..} | ConfigCommand::Delegate {..} | ConfigCommand::Server {..} }
            | Command::Init { .. }
            | Command::Worktree { .. }
            | Command::Work { .. }
            | Command::WorkRun { .. }
            | Command::Storage { .. }
            | Command::UpdateCheck
            | Command::Cg { .. }
            | Command::Doctor { .. }
            | Command::Contract { .. }
            | Command::Office { .. }
            | Command::Tutor { .. }
            | Command::Book { .. }
            | Command::Practice { .. }
            | Command::View { .. }
            | Command::Trans { .. }
            | Command::Agent { .. }
            | Command::Todo { .. }
            | Command::Plan { .. }
            | Command::Receipt { .. }
            | Command::Discussion { .. }
            | Command::Ledger { .. }
            | Command::Compress { .. }
            | Command::Decompress { .. }
            | Command::Merge { .. }
            | Command::Sync { .. }
            | Command::SyncPeer
            | Command::VersionMatrix { .. }
    ) {
        let paths = if cli.scope == Scope::All {
            resolve_live_read_store_paths(cli.scope, &cwd, true)?
        } else {
            vec![resolve_live_store_path(cli.scope, &cwd)?]
        };
        for path in paths {
            if work::schema_migration_needed(&path.path)? {
                Store::open(scope_name(path.scope), &path.path)?;
            }
        }
    }
    let mut result = match cli.command {
        Command::VersionMatrix {manifest,gitea,authenticated,receipt_index} => {
            changeset::reject_selector(selected_changeset.as_deref(), "version-matrix")?;
            if cli.scope != Scope::Project {
                return Err(AppError::new("invalid_scope", "version-matrix requires project scope"));
            }
            crate::version_matrix::inspect(&manifest, gitea.as_deref(), authenticated, receipt_index.as_deref())
        }
        Command::Ledger { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "ledger")?;
            if cli.scope != Scope::Project {
                return Err(AppError::new("unsupported_scope", "ledger requires project scope"));
            }
            let path = resolve_live_store_path(cli.scope, &cwd)?;
            project_root(&path)?;
            let memory = config::resolve_memory("project", &path.path)?;
            if memory.setting == config::MemorySetting::Disabled {
                return Err(AppError::new("memory_disabled", "temporal memory is disabled for this scope"));
            }
            match command {
                LedgerCommand::Apply { json } => {
                    let raw = read_memory_json(&path, &cwd, &json)?;
                    let event = serde_json::from_str(&raw)
                        .map_err(|_| AppError::new("invalid_ledger_event", "expected a ledger event with known metadata fields"))?;
                    Store::open("project", &path.path)?.ledger_apply(event, memory.max_bytes)
                }
                LedgerCommand::Observe { stream, position } =>
                    Store::open("project", &path.path)?.ledger_observe(&stream, position, memory.max_bytes),
                LedgerCommand::Cursor { stream } =>
                    Store::open_read_only("project", &path.path)?.ledger_cursor(&stream),
                LedgerCommand::Show { issue_id, at } =>
                    Store::open_read_only("project", &path.path)?.ledger_show(&issue_id, at.unwrap_or_else(chrono::Utc::now)),
                LedgerCommand::List { limit, offset } => {
                    validate_limit(limit)?;
                    validate_offset(offset)?;
                    Store::open_read_only("project", &path.path)?.ledger_list(limit, offset)
                }
            }
        }
        Command::Worktree { command: WorktreeCommand::Preflight { target, offset, limit } } => {
            changeset::reject_selector(selected_changeset.as_deref(), "worktree preflight")?;
            validate_limit(limit)?;
            validate_offset(offset)?;
            crate::worktree::preflight(&cwd, &target, cli.shared_wiki.as_deref(), offset, limit)
        }
        Command::Cloud { server, command } => {
            let space=cli.selected_space.as_deref().ok_or_else(||AppError::new("space_required","cloud requires --space SPACE_ID"))?;
            changeset::reject_selector(selected_changeset.as_deref(),"cloud")?;
            let query=match command {
                CloudCommand::Blob {hash,offset,limit,head,epoch}=>crate::team::CloudQuery::Blob {hash,offset,limit,head,epoch},
                CloudCommand::Objects {kind,limit,offset,head,epoch}=>crate::team::CloudQuery::Objects {kind,limit,offset,head,epoch},
                CloudCommand::Object {kind,key,head,epoch}=>crate::team::CloudQuery::Object {kind,key,head,epoch},
                CloudCommand::Search {query,limit}=>crate::team::CloudQuery::Search {query,limit},
                CloudCommand::Get {slug}=>crate::team::CloudQuery::Get {slug},
                CloudCommand::List {limit,offset}=>crate::team::CloudQuery::List {limit,offset},
            };
            crate::replica::cloud_query(&server,space,&query)
        },
        Command::Space { command } => {
            changeset::reject_selector(selected_changeset.as_deref(),"space")?;
            match command {
                SpaceCommand::Bind {space,import_project} => crate::replica::bind_project(&cwd,Some(&space),import_project),
                SpaceCommand::Unbind => crate::replica::bind_project(&cwd,None,false),
                SpaceCommand::Join {space,server,device,manual} => {
                    let result=crate::replica::join_space(&server,&space,&device,!manual)?;
                    if !manual {crate::replica::start_worker(result["reference"].as_str().unwrap())?;}
                    Ok(result)
                },
                SpaceCommand::Supervise => crate::replica::supervise(),
                SpaceCommand::Watch {space} => crate::replica::watch_space(&space),
                SpaceCommand::Configure {space,interval_ms,automatic} => crate::replica::configure_space(&space,interval_ms,automatic),
                SpaceCommand::Candidate {space,session,if_digest,reference,offset,limit} => crate::replica::conflict_candidate(&space,&session,&if_digest,&reference,offset,limit),
                SpaceCommand::Conflicts {space} => crate::replica::conflict_packet(&space),
                SpaceCommand::Claim {space,session,if_digest,claim} => crate::replica::claim_conflict(&space,&session,&if_digest,claim.as_deref()),
                SpaceCommand::Resolve {space,session,if_digest,file,claim} => crate::replica::resolve_space(&space,&session,&if_digest,&file,claim.as_deref()),
                SpaceCommand::Sync {space} => crate::replica::sync_space(&space),
                SpaceCommand::List => crate::replica::list_spaces(),
                SpaceCommand::Show {space} => crate::replica::show_space(&space),
            }
        }
        Command::Login { server, name, key_stdin } => {
            changeset::reject_selector(selected_changeset.as_deref(), "login")?;
            if key_stdin { crate::replica::login_key(&server) } else {crate::replica::login(&server,&name)}
        }
        Command::Logout { server } => {
            changeset::reject_selector(selected_changeset.as_deref(), "logout")?;
            crate::replica::logout(&server)
        }
        Command::Recovery {server,json} => {
            changeset::reject_selector(selected_changeset.as_deref(),"recovery")?;
            let space=cli.selected_space.as_deref().ok_or_else(||AppError::new("invalid_space","recovery requires --space SPACE_ID"))?;
            crate::replica::recovery_json(&server,space,&json)
        }
        Command::Server { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "server")?;
            match command {
                ServerCommand::Backup {data,output} => crate::team::snapshot_server(&data,&output,None),
                ServerCommand::Restore {backup,authority_data,output} => crate::team::snapshot_server(&backup,&output,Some(&authority_data)),
                ServerCommand::RotateToken {data} => crate::team::rotate_access_token(&data),
                ServerCommand::Run { config } => crate::team::run(&config),
                ServerCommand::Init { data, admin_email, name } => crate::team::initialize(&data,&admin_email,&name),
            }
        }
        Command::Receipt { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "receipt")?;
            let path = resolve_live_store_path(cli.scope, &cwd)?;
            command.run(scope_name(path.scope), &path.path)
        }
        Command::Discussion { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "discussion")?;
            ensure_scope_supported(cli.scope, false, "discussion")?;
            let p=resolve_live_store_path(cli.scope,&cwd)?;
            match command {
                DiscussionCommand::Apply { json } => {
                    let raw=read_memory_json(&p,&cwd,&json)?;
                    let input=crate::contracts::parse::<store::DiscussionInput>("discussion", &raw)?;
                    Store::open(scope_name(p.scope),&p.path)?.discussion_apply(input)
                }
                DiscussionCommand::List {context,offset,limit} => Store::open_for_read(scope_name(p.scope),&p.path)?.discussion_list(&context,offset,limit),
                DiscussionCommand::Item {id,item,context} => Store::open_for_read(scope_name(p.scope),&p.path)?.discussion_item(&id,&context,&item),
                DiscussionCommand::Show {id,context,offset,limit} => Store::open_for_read(scope_name(p.scope),&p.path)?.discussion_read(&id,&context,"show",offset,limit),
                DiscussionCommand::Export {id,context} => Store::open_for_read(scope_name(p.scope),&p.path)?.discussion_read(&id,&context,"export",0,100),
                DiscussionCommand::Current {id,context} => Store::open_for_read(scope_name(p.scope),&p.path)?.discussion_read(id.as_deref().unwrap_or(""),&context,"current",0,20),
                DiscussionCommand::History {id,context,offset,limit} => Store::open_for_read(scope_name(p.scope),&p.path)?.discussion_read(&id,&context,"history",offset,limit),
            }
        }

        Command::Doctor { context, verbose } => {
            changeset::reject_selector(selected_changeset.as_deref(), "doctor")?;
            ensure_scope_supported(cli.scope, false, "doctor")?;
            crate::agent::doctor(&cwd, context.as_deref(), verbose)
        }
        Command::Contract { name } => crate::contracts::describe(&name),
        Command::Serve { mcp, path } => {
            changeset::reject_selector(selected_changeset.as_deref(), "serve")?;
            if !mcp {
                return Err(AppError::new(
                    "invalid_serve_mode",
                    "only `lwc serve --mcp` is supported",
                ));
            }
            crate::mcp::serve(path.as_deref())
        }
        Command::Init { no_git_exclude } => {
            changeset::reject_selector(selected_changeset.as_deref(), "init")?;
            ensure_scope_supported(cli.scope, false, "init")?;
            let store_path = init_store_path(cli.scope, &cwd)?;
            let git_exclude =
                configure_git_exclude(store_path.scope, &store_path.path, no_git_exclude)?;
            let (mut store, created) =
                Store::initialize(scope_name(store_path.scope), &store_path.path)?;
            store.materialize()?;
            let mut response = json!({
                "scope": scope_name(store_path.scope),
                "database": store_path.path,
                "created": created,
                "git_exclude": git_exclude,
                "recommendations": {
                    "md_trans": {
                        "default": "disabled",
                        "config_show": "lwc config show",
                        "convert": "lwc trans INPUT --output OUTPUT.md",
                        "ingest_after_review": "lwc source add OUTPUT.md",
                        "automatic_actions": [],
                        "engines": {
                            "anydoc": {
                                "install": "npm install --global @firecrawl/anydoc",
                                "configure": "lwc config set --trans anydoc",
                                "repository": "https://github.com/firecrawl/anydoc"
                            },
                            "markitdown": {
                                "install": "python3 -m pip install 'markitdown[all]'",
                                "configure": "lwc config set --trans markitdown",
                                "repository": "https://github.com/microsoft/markitdown"
                            }
                        }
                    }
                }
            });
            if store_path.scope == Scope::Project {
                response["recommendations"]["lwc_readiness"] =
                    crate::agent::readiness(&cwd)?;
            }
            Ok(response)
        }
        Command::Storage { since } => {
            changeset::reject_selector(selected_changeset.as_deref(), "storage")?;
            ensure_scope_supported(cli.scope, false, "storage")?;
            let store = init_store_path(cli.scope, &cwd)?;
            let checkout = if cli.scope == Scope::Project {
                Some(crate::scope::code_store(&cwd)?)
            } else { None };
            crate::storage::sample(&store, checkout.as_ref(), since.as_deref())
        }
        Command::Work { command } => {
            ensure_scope_supported(cli.scope, false, "work")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                WorkCommand::List => work::list(&store_path),
                WorkCommand::Status { id } => work::status(&store_path, &id),
                WorkCommand::Watch { id } => work::watch(&store_path, &id),
                WorkCommand::Cancel { id } => work::cancel(&store_path, &id),
                WorkCommand::Resume { id } => work::resume(&store_path, &id),
            }
        }
        Command::WorkRun { root, id } => {
            changeset::reject_selector(selected_changeset.as_deref(), "work runner")?;
            work::run(&root, &id)
        }
        Command::UpdateCheck => {
            crate::update::run_checker();
            Ok(Value::Null)
        }
        Command::Cg { command, require_fresh, require_complete, files } => {
            changeset::reject_selector(selected_changeset.as_deref(), "cg")?;
            ensure_scope_supported(cli.scope, false, "cg")?;
            let store_path = if cli.scope == Scope::Project {
                crate::scope::code_store(&cwd)?
            } else {
                init_store_path(cli.scope, &cwd)?
            };
            let relation = matches!(&command, CgCommand::Run(args) if args.first().and_then(|v| v.to_str()).is_some_and(codegraph::relationship_query));
            let inspect = matches!(&command, CgCommand::Inspect);
            let health = if require_complete || require_fresh || !files.is_empty() || relation || inspect {
                let health = codegraph::query_health(&store_path, &cwd, &files, require_fresh)?;
                if require_complete { codegraph::require_complete(&health)?; }
                Some(health)
            } else { None };
            match command {
                CgCommand::Configure { executable, bundled: _ } => codegraph::configure(&store_path, executable.as_deref()),
                CgCommand::Tools => crate::mcp::codegraph_tools(store_path.checkout()),
                CgCommand::Inspect if health.as_ref().is_some_and(|h| h["state"] != "ready") =>
                    codegraph::status_at(&store_path, &cwd, health),
                CgCommand::Inspect => codegraph::run(&store_path, &[OsString::from("status")]),
                CgCommand::Check { files, require_fresh } => codegraph::check_files(&store_path, &cwd, &files, require_fresh),
                CgCommand::Init { verbose } => codegraph::init(&store_path, verbose),
                CgCommand::Status => codegraph::status_at(&store_path, &cwd, health),
                CgCommand::Run(args) => {
                    let result = codegraph::run(&store_path, &args)?;
                    if relation && let Some(health) = health { eprintln!("LWC_CODEGRAPH_HEALTH {health}"); }
                    Ok(result)
                }
            }
        }
        Command::Office {
            command: OfficeCommand::Run(args),
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "office")?;
            crate::office::run(&cwd, &args)
        }
        Command::Tutor {
            command: LearningPluginCommand::Run(args),
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "tutor")?;
            crate::learning_runtime::run(crate::learning_runtime::Plugin::Tutor, &cwd, &args)
        }
        Command::Book {
            command: LearningPluginCommand::Run(args),
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "book")?;
            crate::learning_runtime::run(crate::learning_runtime::Plugin::Book, &cwd, &args)
        }
        Command::Practice {
            command: LearningPluginCommand::Run(args),
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "practice")?;
            crate::learning_runtime::run(crate::learning_runtime::Plugin::Practice, &cwd, &args)
        }
        Command::View { port, no_open } => {
            changeset::reject_selector(selected_changeset.as_deref(), "view")?;
            ensure_scope_supported(cli.scope, false, "view")?;
            let store_path = resolve_live_store_path(cli.scope, &cwd)?;
            view::run(store_path, port, no_open)
        }
        Command::Changeset { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "changeset")?;
            ensure_scope_supported(cli.scope, false, "changeset")?;
            let live = resolve_live_store_path(cli.scope, &cwd)?;
            match command {
                ChangesetCommand::Begin { name } => to_json(changeset::begin(&live, &name)?),
                ChangesetCommand::List => to_json(changeset::list(&live, 1000)?),
                ChangesetCommand::Show { name, limit } => {
                    validate_limit(limit)?;
                    to_json(changeset::show(&live, &name, limit)?)
                }
                ChangesetCommand::Commit {
                    name,
                    allow_lint_issues,
                    reason,
                } => to_json(changeset::commit(
                    &live,
                    &name,
                    allow_lint_issues,
                    reason.as_deref(),
                )?),
                ChangesetCommand::Discard { name } => to_json(changeset::discard(&live, &name)?),
                ChangesetCommand::Rollback { changeset_id } => {
                    to_json(changeset::rollback(&live, &changeset_id)?)
                }
            }
        }
        Command::Schema { command } => {
            ensure_scope_supported(cli.scope, false, "schema")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                SchemaCommand::Set { file } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let schema = read_utf8(&file, true)?;
                    require_text("schema", &schema)?;
                    let response = store.schema_set(&schema)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                SchemaCommand::Show => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    to_json(store.schema_show()?)
                }
            }
        }
        Command::Purpose { command } => {
            ensure_scope_supported(cli.scope, false, "purpose")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                PurposeCommand::Set { file } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let purpose = read_utf8(&file, true)?;
                    require_text("purpose", &purpose)?;
                    let response = store.purpose_set(&purpose)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                PurposeCommand::Show => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    to_json(store.purpose_show()?)
                }
            }
        }
        Command::Source { command } => {
            ensure_scope_supported(cli.scope, false, "source")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                SourceCommand::Add {
                    file,
                    title,
                    allow_external_source,
                    acknowledge_sensitive_source,
                } => {
                    let input = prepare_source_input(
                        &store_path,
                        &file,
                        title,
                        allow_external_source,
                        acknowledge_sensitive_source,
                    )?;
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.source_add(input)?;
                    materialize_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                SourceCommand::AddDir {
                    directory,
                    allow_external_source,
                    acknowledge_sensitive_source,
                } => {
                    validate_source_scope(&store_path, &directory, allow_external_source)?;
                    let files = collect_documents(&directory).map_err(|error| {
                        AppError::new("invalid_source_directory", error.to_string())
                    })?;
                    let discovered = files.len();
                    let mut skipped_files = Vec::new();
                    let inputs = files.into_iter().map(|file| {
                        let resolved = match validate_source_scope(
                            &store_path,
                            &file,
                            allow_external_source,
                        ) {
                            Ok(path) => path,
                            Err(error) if error.code == "io_error" => {
                                skipped_files.push(file.display().to_string());
                                return Ok(None);
                            }
                            Err(error) => return Err(error),
                        };
                        let content = match read_utf8(&resolved, false) {
                            Ok(content) if !content.trim().is_empty() => content,
                            _ => {
                                skipped_files.push(file.display().to_string());
                                return Ok(None);
                            }
                        };
                        validate_sensitive_source(
                            &resolved,
                            &content,
                            acknowledge_sensitive_source,
                        )?;
                        let title = file
                            .strip_prefix(&directory)
                            .unwrap_or(&file)
                            .to_string_lossy()
                            .replace('\\', "/");
                        Ok(Some(SourceAddInput {
                            title: Some(title),
                            origin: file.display().to_string(),
                            tracked_path: Some(tracked_source_path(&store_path, &resolved)?),
                            content,
                        }))
                    });
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let responses = store.source_add_stream(inputs)?;
                    let created = responses.iter().filter(|response| response.created).count();
                    let duplicates = responses.len() - created;
                    if !responses.is_empty() {
                        materialize_if_live(&mut store, selected_changeset.as_deref())?;
                    }
                    if !skipped_files.is_empty() {
                        let examples = skipped_files
                            .iter()
                            .take(10)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(AppError::new(
                            "partial_import",
                            format!(
                                "imported {created} new and reused {duplicates} sources, but skipped {} files: {examples}; fix them and rerun (the import is idempotent)",
                                skipped_files.len()
                            ),
                        ));
                    }
                    Ok(json!({
                        "scope": scope_name(store_path.scope),
                        "database": store_path.path,
                        "discovered": discovered,
                        "created": created,
                        "duplicates": duplicates,
                        "skipped": skipped_files.len(),
                        "skipped_files": skipped_files,
                    }))
                }
                SourceCommand::AddManifest {
                    manifest,
                    allow_external_source,
                    acknowledge_sensitive_source,
                } => {
                    let raw = read_utf8(&manifest, false)?;
                    let parsed: SourceManifest = serde_json::from_str(&raw)
                        .map_err(|error| AppError::new("invalid_manifest", error.to_string()))?;
                    if parsed.sources.is_empty() {
                        return Err(AppError::new(
                            "invalid_manifest",
                            "manifest sources must not be empty",
                        ));
                    }
                    let base = manifest.parent().unwrap_or_else(|| Path::new("."));
                    let mut paths = Vec::with_capacity(parsed.sources.len());
                    let mut inputs = Vec::with_capacity(parsed.sources.len());
                    for entry in parsed.sources {
                        let path = base.join(entry.path);
                        let input = prepare_source_input(
                            &store_path,
                            &path,
                            entry.title,
                            allow_external_source,
                            acknowledge_sensitive_source,
                        )?;
                        paths.push(path);
                        inputs.push(input);
                    }

                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let responses = store.source_add_many(inputs)?;
                    let created = responses.iter().filter(|response| response.created).count();
                    let duplicates = responses.len() - created;
                    let sources = paths
                        .into_iter()
                        .zip(responses)
                        .map(|(path, response)| {
                            json!({
                                "path": path,
                                "source": response.source,
                                "created": response.created
                            })
                        })
                        .collect::<Vec<_>>();
                    materialize_if_live(&mut store, selected_changeset.as_deref())?;
                    Ok(json!({
                        "scope": scope_name(store_path.scope),
                        "database": store_path.path,
                        "created": created,
                        "duplicates": duplicates,
                        "sources": sources
                    }))
                }
                SourceCommand::List { limit, offset } => {
                    let store = open_query(&store_path)?;
                    validate_limit(limit)?;
                    validate_offset(offset)?;
                    to_json(store.source_list(limit, offset)?)
                }
                SourceCommand::Status {
                    source_ids,
                    all,
                    allow_external_source,
                } => {
                    let mut store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    let selected = store.source_status_targets(source_ids.clone(), all)?;
                    let mut resolved = BTreeMap::new();
                    for target in &selected.targets {
                        if !resolved.contains_key(&target.tracked_path) {
                            resolved.insert(
                                target.tracked_path.clone(),
                                resolve_tracked_source_path(
                                    &store_path,
                                    &target.tracked_path,
                                    allow_external_source,
                                )?,
                            );
                        }
                    }
                    let mut live = BTreeMap::new();
                    for (tracked_path, path) in resolved {
                        let source = prepare_live_source(
                            &store_path,
                            path,
                            allow_external_source,
                            MAX_INPUT_BYTES,
                        )?;
                        live.insert(tracked_path, inspect_prepared_source(source));
                    }
                    let current = store.source_status_targets(source_ids, all)?;
                    ensure_source_status_unchanged(&selected, &current)?;
                    let checks = selected
                        .targets
                        .into_iter()
                        .map(|target| {
                            let live = live
                                .get(&target.tracked_path)
                                .expect("every preflighted path is inspected");
                            let filesystem_state = if live.state == "hashed" {
                                if live.content_hash.as_deref()
                                    == Some(target.head_content_hash.as_str())
                                {
                                    "current"
                                } else {
                                    "modified"
                                }
                            } else {
                                live.state
                            };
                            SourceStatusCheck {
                                requested_source_id: target.requested_source_id,
                                tracked_path: target.tracked_path,
                                head_source_id: target.head_source_id,
                                head_revision: target.head_revision,
                                lineage_state: if target.requested_source_id
                                    == target.head_source_id
                                {
                                    "current"
                                } else {
                                    "superseded"
                                },
                                filesystem_state,
                                head_content_hash: target.head_content_hash,
                                live_content_hash: live.content_hash.clone(),
                                live_bytes: live.bytes,
                                message: live.message.clone(),
                            }
                        })
                        .collect();
                    to_json(SourceStatusResponse {
                        scope: scope_name(store_path.scope).to_string(),
                        database: store_path.path.display().to_string(),
                        checked_at_unix_ms: SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map_err(|error| AppError::new("system_time_error", error.to_string()))?
                            .as_millis(),
                        checks,
                        untracked_source_ids: selected.untracked_source_ids,
                    })
                }
                SourceCommand::Diff {
                    id,
                    path,
                    to_source,
                    max_chars,
                    allow_external_source,
                    acknowledge_sensitive_source,
                } => run_source_diff(
                    &store_path,
                    id,
                    path.as_deref(),
                    to_source,
                    max_chars,
                    allow_external_source,
                    acknowledge_sensitive_source,
                ),
                SourceCommand::Show {
                    id,
                    offset_chars,
                    max_chars,
                } => {
                    let store = open_query(&store_path)?;
                    validate_offset(offset_chars)?;
                    if max_chars == Some(0) {
                        return Err(AppError::new(
                            "invalid_limit",
                            "max-chars must be greater than zero",
                        ));
                    }
                    to_json(store.source_show(id, offset_chars, max_chars)?)
                }
                SourceCommand::Refs { id, limit, offset } => {
                    let store = open_query(&store_path)?;
                    validate_limit(limit)?;
                    validate_offset(offset)?;
                    to_json(store.source_refs(id, limit, offset)?)
                }
                SourceCommand::Remove { id } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.source_remove(id)?;
                    materialize_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
            }
        }
        Command::Page { command } => {
            ensure_scope_supported(cli.scope, false, "page")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                PageCommand::Put {
                    slug,
                    title,
                    kind,
                    summary,
                    file,
                    source_ids,
                    provenance,
                } => {
                    if let Some(name) = selected_changeset.as_deref() {
                        let live = resolve_live_store_path(cli.scope, &cwd)?;
                        changeset::prepare_page_touch(&live, name, &slug, &source_ids)?;
                    }
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    require_text("slug", &slug)?;
                    require_text("title", &title)?;
                    require_text("kind", &kind)?;
                    let body = read_utf8(&file, true)?;
                    require_text("page body", &body)?;
                    let response = store.page_put(PagePutInput {
                        slug,
                        title,
                        kind: Some(kind),
                        summary: Some(summary),
                        body,
                        source_ids,
                        provenance: provenance
                            .into_iter()
                            .map(|value| value.as_str().to_string())
                            .collect(),
                    })?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                PageCommand::List { limit, offset } => {
                    let store = open_query(&store_path)?;
                    validate_limit(limit)?;
                    validate_offset(offset)?;
                    to_json(store.page_list(limit, offset)?)
                }
                PageCommand::Show { slug } => {
                    let store = open_query(&store_path)?;
                    to_json(store.page_show(&slug)?)
                }
                PageCommand::Links { slug } => {
                    let store = open_query(&store_path)?;
                    to_json(store.page_links(&slug)?)
                }
                PageCommand::Remove { slug } => {
                    if let Some(name) = selected_changeset.as_deref() {
                        let live = resolve_live_store_path(cli.scope, &cwd)?;
                        changeset::prepare_page_touch(&live, name, &slug, &[])?;
                    }
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.page_remove(&slug)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
            }
        }
        Command::Tag {
            command: TagCommand::List,
        } if cli.scope == Scope::All => {
            let paths = resolve_effective_read_store_paths(
                cli.scope,
                &cwd,
                selected_changeset.as_deref(),
            )?;
            let stores = paths
                .into_iter()
                .map(|path| {
                    Store::open_for_read(scope_name(path.scope), &path.path)?.tag_list()
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(json!({"scope": "all", "stores": stores}))
        }
        Command::Tag { command } => {
            ensure_scope_supported(cli.scope, false, "tag")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                TagCommand::Set {
                    tag,
                    page,
                    priority,
                    reason,
                } => {
                    if let Some(name) = selected_changeset.as_deref() {
                        let live = resolve_live_store_path(cli.scope, &cwd)?;
                        changeset::prepare_tag_touch(&live, name, &tag, Some(&page), false)?;
                    }
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    store.tag_set(&tag, &page, priority, &reason)
                }
                TagCommand::Remove { tag, page } => {
                    if let Some(name) = selected_changeset.as_deref() {
                        let live = resolve_live_store_path(cli.scope, &cwd)?;
                        changeset::prepare_tag_touch(&live, name, &tag, Some(&page), false)?;
                    }
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    store.tag_remove(&tag, &page)
                }
                TagCommand::Delete { tag } => {
                    if let Some(name) = selected_changeset.as_deref() {
                        let live = resolve_live_store_path(cli.scope, &cwd)?;
                        changeset::prepare_tag_touch(&live, name, &tag, None, false)?;
                    }
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    store.tag_delete(&tag)
                }
                TagCommand::Autoload {
                    tag,
                    enable,
                    disable: _,
                    priority,
                    limit,
                    max_chars,
                    reason,
                } => {
                    if let Some(name) = selected_changeset.as_deref() {
                        let live = resolve_live_store_path(cli.scope, &cwd)?;
                        changeset::prepare_tag_touch(&live, name, &tag, None, enable)?;
                    }
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    store.tag_autoload(&tag, enable, priority, limit, max_chars, &reason)
                }
                TagCommand::List => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    store.tag_list()
                }
            }
        }
        Command::Todo { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "todo")?;
            if cli.scope != Scope::All {
                let path = resolve_live_store_path(cli.scope, &cwd)?;
                require_capability("todo", &path)?;
            }
            match command {
                TodoCommand::Add { title,tags,cue,detail,parent,target_at,request_id,json } => {
                    ensure_scope_supported(cli.scope,false,"todo add")?; let path=resolve_live_store_path(cli.scope,&cwd)?;
                    let input=if let Some(raw)=json { let raw=read_memory_json(&path,&cwd,&raw)?; serde_json::from_str::<store::TodoCreateInput>(&raw).map_err(|e|AppError::new("invalid_input",format!("invalid Todo JSON: {e}")))? } else { store::TodoCreateInput{title:title.ok_or_else(||AppError::new("invalid_input","title is required unless --json is used"))?,tags,cue,detail,parent_id:parent,target_at,request_id} };
                    Store::open(scope_name(path.scope),&path.path)?.todo_add(input)
                }
                TodoCommand::List { state,tag,parent,context,limit,offset } => {
                    if let Some(context)=context { ensure_scope_supported(cli.scope,false,"todo list --context")?; let path=resolve_live_store_path(cli.scope,&cwd)?; return Store::open_for_read(scope_name(path.scope),&path.path)?.tracked_todos(&context); }
                    validate_limit(limit)?; let state=state.as_deref().or(Some("open")); let paths=resolve_live_read_store_paths(cli.scope,&cwd,true)?; let mut todos=Vec::new(); let mut enabled=false; for path in paths { if capability_enabled("todo",&path)? { enabled=true; todos.extend(Store::open_for_read(scope_name(path.scope),&path.path)?.todo_query(None,state,tag.as_deref(),parent.as_deref(),limit+offset,0)?); } } if !enabled { return Err(capability_disabled("todo")); } todos.sort_by(|a,b|b["updated_at"].as_str().cmp(&a["updated_at"].as_str()).then_with(||a["scope"].as_str().cmp(&b["scope"].as_str())).then_with(||a["id"].as_str().cmp(&b["id"].as_str()))); let todos=todos.into_iter().skip(offset).take(limit).collect::<Vec<_>>(); Ok(json!({"returned":todos.len(),"todos":todos}))
                }
                TodoCommand::Search { query,state,tag,parent,limit,offset } => { require_text("query",&query)?;validate_limit(limit)?;let paths=resolve_live_read_store_paths(cli.scope,&cwd,true)?;let mut todos=Vec::new();let mut enabled=false;for path in paths{if capability_enabled("todo",&path)?{enabled=true;todos.extend(Store::open_for_read(scope_name(path.scope),&path.path)?.todo_query(Some(&query),state.as_deref(),tag.as_deref(),parent.as_deref(),limit+offset,0)?)}}if !enabled{return Err(capability_disabled("todo"));}todos.sort_by(|a,b|b["updated_at"].as_str().cmp(&a["updated_at"].as_str()).then_with(||a["id"].as_str().cmp(&b["id"].as_str())));let todos=todos.into_iter().skip(offset).take(limit).collect::<Vec<_>>();Ok(json!({"returned":todos.len(),"todos":todos})) }
                TodoCommand::Show { todo_id } => {ensure_scope_supported(cli.scope,false,"todo show")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open_for_read(scope_name(p.scope),&p.path)?.todo_show(&todo_id)}
                TodoCommand::Update { todo_id,if_revision,title,cue,clear_cue,detail,clear_detail,target_at,clear_target_at,add_tags,remove_tags } => {ensure_scope_supported(cli.scope,false,"todo update")?;let p=resolve_live_store_path(cli.scope,&cwd)?;let input=store::TodoUpdateInput{title,cue:if clear_cue{Some(None)}else{cue.map(Some)},detail:if clear_detail{Some(None)}else{detail.map(Some)},target_at:if clear_target_at{Some(None)}else{target_at.map(Some)},add_tags,remove_tags};Store::open(scope_name(p.scope),&p.path)?.todo_update(&todo_id,if_revision,input)}
                TodoCommand::Done { todo_id,if_revision,result } => {ensure_scope_supported(cli.scope,false,"todo done")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.todo_transition(&todo_id,if_revision,"done",Some(&result))}
                TodoCommand::Cancel { todo_id,if_revision,reason } => {ensure_scope_supported(cli.scope,false,"todo cancel")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.todo_transition(&todo_id,if_revision,"cancelled",Some(&reason))}
                TodoCommand::Reopen { todo_id,if_revision } => {ensure_scope_supported(cli.scope,false,"todo reopen")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.todo_transition(&todo_id,if_revision,"open",None)}
                TodoCommand::Track { todo_id,context } => {ensure_scope_supported(cli.scope,false,"todo track")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.todo_track(&todo_id,&context)}
                TodoCommand::Untrack { todo_id,context } => {ensure_scope_supported(cli.scope,false,"todo untrack")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.todo_untrack(&todo_id,&context)}
            }
        }
        Command::Plan { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "plan")?;
            if cli.scope != Scope::All {
                let path = resolve_live_store_path(cli.scope, &cwd)?;
                require_capability("plan", &path)?;
            }
            match command {
                PlanCommand::History { plan_id } => { ensure_scope_supported(cli.scope,false,"plan history")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open_for_read(scope_name(p.scope),&p.path)?.plan_history(&plan_id) }
                PlanCommand::Reconcile { plan_id, from, limit } => { ensure_scope_supported(cli.scope,false,"plan reconcile")?;validate_limit(limit)?;let p=resolve_live_store_path(cli.scope,&cwd)?;let file = from.map(|path| read_memory_json(&p,&cwd,&format!("@{}",path.display()))).transpose()?;Store::open_for_read(scope_name(p.scope),&p.path)?.plan_reconcile(&plan_id,file.as_deref(),limit) }
                PlanCommand::Create { title,objective,done_when,tags,constraints,steps,request_id,json } => {ensure_scope_supported(cli.scope,false,"plan create")?;let p=resolve_live_store_path(cli.scope,&cwd)?;let input=if let Some(raw)=json{let raw=read_memory_json(&p,&cwd,&raw)?;crate::contracts::parse::<store::PlanCreateInput>("plan-create", &raw)?}else{store::PlanCreateInput{title:title.ok_or_else(||AppError::new("invalid_input","title is required"))?,objective:objective.ok_or_else(||AppError::new("invalid_input","--objective is required"))?,done_when:done_when.ok_or_else(||AppError::new("invalid_input","--done-when is required"))?,tags,constraints,steps:steps.into_iter().map(|title|store::PlanStepInput{title,verify:None}).collect(),request_id}};Store::open(scope_name(p.scope),&p.path)?.plan_create(input)}
                PlanCommand::Current { context,tag,limit,offset } => if let Some(context)=context { ensure_scope_supported(cli.scope,false,"plan current --context")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open_for_read(scope_name(p.scope),&p.path)?.tracked_plan(&context) } else { plan_list_response(cli.scope,&cwd,None,Some("active"),tag.as_deref(),limit,offset) },
                PlanCommand::List { state,tag,limit,offset } => plan_list_response(cli.scope,&cwd,None,state.as_deref(),tag.as_deref(),limit,offset),
                PlanCommand::Search { query,state,tag,limit,offset } => {require_text("query",&query)?;plan_list_response(cli.scope,&cwd,Some(&query),state.as_deref(),tag.as_deref(),limit,offset)},
                PlanCommand::Show { plan_id } => {ensure_scope_supported(cli.scope,false,"plan show")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open_for_read(scope_name(p.scope),&p.path)?.plan_show(&plan_id)}
                PlanCommand::Brief { plan_id } => {ensure_scope_supported(cli.scope,false,"plan brief")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open_for_read(scope_name(p.scope),&p.path)?.plan_brief(&plan_id)}
                PlanCommand::Advance { plan_id,if_revision,done,result,next } => {ensure_scope_supported(cli.scope,false,"plan advance")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.plan_advance(&plan_id,if_revision,&done,&result,next.as_deref())}
                PlanCommand::Block { plan_id,if_revision,step,reason } => {ensure_scope_supported(cli.scope,false,"plan block")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.plan_block(&plan_id,if_revision,&step,&reason)}
                PlanCommand::Revise { plan_id,if_revision,reason,json } => {ensure_scope_supported(cli.scope,false,"plan revise")?;let p=resolve_live_store_path(cli.scope,&cwd)?;let raw=read_memory_json(&p,&cwd,&json)?;let input=crate::contracts::parse::<store::PlanReviseInput>("plan-revise", &raw)?;Store::open(scope_name(p.scope),&p.path)?.plan_revise(&plan_id,if_revision,&reason,input)}
                PlanCommand::Complete { plan_id,if_revision,result,evidence,done_when_checked } => {ensure_scope_supported(cli.scope,false,"plan complete")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.plan_finish(&plan_id,if_revision,true,Some(&result),Some(&evidence),done_when_checked,None)}
                PlanCommand::Abandon { plan_id,if_revision,reason } => {ensure_scope_supported(cli.scope,false,"plan abandon")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.plan_finish(&plan_id,if_revision,false,None,None,false,Some(&reason))}
                PlanCommand::Track { plan_id,context } => {ensure_scope_supported(cli.scope,false,"plan track")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.plan_track(&plan_id,&context)}
                PlanCommand::Untrack { plan_id,context } => {ensure_scope_supported(cli.scope,false,"plan untrack")?;let p=resolve_live_store_path(cli.scope,&cwd)?;Store::open(scope_name(p.scope),&p.path)?.plan_untrack(&plan_id,&context)}
            }
        }
        Command::Compress { output } => {
            changeset::reject_selector(selected_changeset.as_deref(), "compress")?;
            crate::archive::compress(&cwd, cli.scope, output.as_deref())
        }
        Command::Decompress {
            archive,
            overwrite,
            confirm_overwrite,
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "decompress")?;
            crate::archive::decompress(
                &cwd,
                cli.scope,
                archive.as_deref(),
                overwrite,
                confirm_overwrite.as_deref(),
            )
        }
        Command::Merge {
            archive,
            resume,
            resolve,
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "merge")?;
            crate::archive::merge(
                &cwd,
                cli.scope,
                archive.as_deref(),
                resume.as_deref(),
                resolve.as_deref(),
            )
        }
        Command::Sync { host, directory, mode, resume, resolve, abort } => {
            changeset::reject_selector(selected_changeset.as_deref(), "sync")?;
            crate::sync::run(
                &cwd,
                cli.scope,
                &host,
                directory.as_deref(),
                mode,
                resume.as_deref(),
                resolve.as_deref(),
                abort.as_deref(),
            )
        }
        Command::SyncPeer => {
            changeset::reject_selector(selected_changeset.as_deref(), "sync peer")?;
            crate::sync::peer()
        }
        Command::Load { command } => match command {
            LoadCommand::Tag { tag, limit } => {
                if !(1..=100).contains(&limit) {
                    return Err(AppError::new(
                        "invalid_limit",
                        "tag load limit must be between 1 and 100",
                    ));
                }
                let paths = resolve_effective_read_store_paths(
                    cli.scope,
                    &cwd,
                    selected_changeset.as_deref(),
                )?;
                let stores = paths
                    .into_iter()
                    .map(|path| Store::open_for_read(scope_name(path.scope), &path.path))
                    .collect::<Result<Vec<_>>>()?;
                for store in &stores {
                    store.begin_read_snapshot()?;
                }
                let mut identities = Vec::new();
                let mut found = false;
                for (index, store) in stores.iter().enumerate() {
                    match store.tag_page_identities(&tag, limit + 1) {
                        Ok(rows) => {
                            found = true;
                            identities.extend(rows.into_iter().map(|row| (index, row)));
                        }
                        Err(error) if error.code == "tag_not_found" && cli.scope == Scope::All => {}
                        Err(error) => return Err(error),
                    }
                }
                if !found {
                    return Err(AppError::new(
                        "tag_not_found",
                        format!("tag {} does not exist", tag.trim()),
                    ));
                }
                identities.sort_by(|(_, left), (_, right)| {
                    right
                        .priority
                        .cmp(&left.priority)
                        .then_with(|| scope_priority(&left.scope).cmp(&scope_priority(&right.scope)))
                        .then_with(|| left.page_slug.cmp(&right.page_slug))
                });
                let has_more = identities.len() > limit;
                identities.truncate(limit);
                let mut pages = Vec::with_capacity(identities.len());
                for (ordinal, (store, identity)) in identities.into_iter().enumerate() {
                    pages.push(stores[store].tagged_page(identity, ordinal + 1)?);
                }
                let body_bytes = pages.iter().map(|page| page.page.body.len()).sum::<usize>();
                let body_chars = pages
                    .iter()
                    .map(|page| page.page.body.chars().count())
                    .sum::<usize>();
                Ok(json!({
                    "scope": scope_name(cli.scope),
                    "tag": tag.trim(),
                    "pages": pages,
                    "limit": limit,
                    "returned": pages.len(),
                    "has_more": has_more,
                    "body_bytes": body_bytes,
                    "body_chars": body_chars,
                }))
            }
        },
        Command::Agent { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "agent")?;
            match command {
                AgentCommand::Install {
                    target,
                    location,
                    yes,
                    print_config,
                    no_prompt_hook,
                } => crate::agent::install(
                    &cwd,
                    target.as_deref(),
                    location.map(Into::into),
                    yes,
                    print_config.as_deref(),
                    !no_prompt_hook,
                ),
                AgentCommand::Status { target, location } => crate::agent::status(
                    &cwd,
                    target.as_deref(),
                    location.map(Into::into),
                ),
                AgentCommand::Refresh { target, location } => crate::agent::refresh(
                    &cwd,
                    target.as_deref(),
                    location.map(Into::into),
                ),
                AgentCommand::Uninstall {
                    target,
                    location,
                    yes,
                } => crate::agent::uninstall(
                    &cwd,
                    target.as_deref(),
                    location.map(Into::into),
                    yes,
                ),
                AgentCommand::Hook { agent, event, raw, explain } => {
                    let value = crate::agent::hook(agent.into(), &event, cli.scope, &cwd, explain);
                    if raw {
                        print!("{}", value.as_str().unwrap_or_default());
                        Ok(Value::Null)
                    } else {
                        Ok(value)
                    }
                }
            }
        }
        Command::Ingest { command } => {
            ensure_scope_supported(cli.scope, false, "ingest")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                IngestCommand::List {
                    status,
                    limit,
                    offset,
                } => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    validate_limit(limit)?;
                    validate_offset(offset)?;
                    to_json(store.ingest_list(status.as_deref(), limit, offset)?)
                }
                IngestCommand::Next {
                    context_limit,
                    source_max_chars,
                } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    validate_limit(context_limit)?;
                    if source_max_chars == Some(0) {
                        return Err(AppError::new(
                            "invalid_limit",
                            "source-max-chars must be greater than zero",
                        ));
                    }
                    let response = store.ingest_next(context_limit, source_max_chars)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                IngestCommand::Claim {
                    source_id,
                    context_limit,
                    source_max_chars,
                } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    validate_limit(context_limit)?;
                    if source_max_chars == Some(0) {
                        return Err(AppError::new(
                            "invalid_limit",
                            "source-max-chars must be greater than zero",
                        ));
                    }
                    let response =
                        store.ingest_claim(source_id, context_limit, source_max_chars)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                IngestCommand::Analyze { source_id, file } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let analysis = read_utf8(&file, true)?;
                    require_text("analysis", &analysis)?;
                    let response = store.ingest_analyze(source_id, &analysis)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                IngestCommand::Complete {
                    source_id,
                    no_derived_pages_reason,
                } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    if let Some(reason) = no_derived_pages_reason.as_deref() {
                        require_text("no-derived-pages-reason", reason)?;
                    }
                    let response =
                        store.ingest_complete(source_id, no_derived_pages_reason.as_deref())?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                IngestCommand::Fail { source_id, message } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    require_text("message", &message)?;
                    let response = store.ingest_fail(source_id, &message)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                IngestCommand::Retry { source_id } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.ingest_retry(source_id)?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
            }
        }
        Command::Remember { json } => {
            changeset::reject_selector(selected_changeset.as_deref(), "remember")?;
            ensure_scope_supported(cli.scope, false, "remember")?;
            let store_path = resolve_live_store_path(cli.scope, &cwd)?;
            let raw = read_memory_json(&store_path, &cwd, &json)?;
            let input = store::parse_memory_capsule(&raw)?;
            Store::open(scope_name(store_path.scope), &store_path.path)
                .and_then(|mut store| store.remember(input))
                .map_err(|error| {
                    let source = if json.starts_with('@') {
                        json.as_str()
                    } else if json == "-" {
                        "stdin"
                    } else {
                        "inline"
                    };
                    store::remember_denial_receipt(error, &store_path.path, &raw, source)
                })
        }
        Command::Memory { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "memory")?;
            match command {
                MemoryCommand::Recall {
                    query,
                    since,
                    until,
                    include_superseded,
                    limit,
                } => {
                    ensure_scope_supported(cli.scope, true, "memory recall")?;
                    require_text("query", &query)?;
                    validate_limit(limit)?;
                    let paths = resolve_live_read_store_paths(cli.scope, &cwd, true)?;
                    let mut results = Vec::new();
                    for path in paths {
                        let store = open_query(&path)?;
                        results.extend(store.memory_recall(
                            &query,
                            since.as_deref(),
                            until.as_deref(),
                            include_superseded,
                            limit,
                        )?);
                    }
                    store::sort_memory_results(&mut results);
                    results.truncate(limit);
                    Ok(json!({"query": query, "results": results}))
                }
                MemoryCommand::Show { event_id } => {
                    ensure_scope_supported(cli.scope, false, "memory show")?;
                    let path = resolve_live_store_path(cli.scope, &cwd)?;
                    open_query(&path)?.memory_show(&event_id)
                }
                MemoryCommand::Feedback {
                    event_id,
                    signal,
                    reason,
                } => {
                    ensure_scope_supported(cli.scope, false, "memory feedback")?;
                    let path = resolve_live_store_path(cli.scope, &cwd)?;
                    Store::open(scope_name(path.scope), &path.path)?.memory_feedback(
                        &event_id,
                        signal.as_str(),
                        &reason,
                    )
                }
                MemoryCommand::Status => {
                    ensure_scope_supported(cli.scope, false, "memory status")?;
                    let path = resolve_live_store_path(cli.scope, &cwd)?;
                    open_query(&path)?.memory_status()
                }
                MemoryCommand::Maintain => {
                    ensure_scope_supported(cli.scope, false, "memory maintain")?;
                    let path = resolve_live_store_path(cli.scope, &cwd)?;
                    Store::open(scope_name(path.scope), &path.path)?.memory_maintain()
                }
            }
        }
        Command::Config { command } => {
            ensure_scope_supported(cli.scope, false, "config")?;
            if selected_changeset.is_some() {
                return Err(AppError::new(
                    "changeset_command_not_supported",
                    "configuration is deployment-local and cannot be changed in a changeset",
                ));
            }
            if let ConfigCommand::Server {server,..}=&command { return crate::replica::configure_server(server); }
            if let ConfigCommand::Delegate {server,agent_id,grant_space,write,output}=&command {
                let output=if output.is_absolute(){output.clone()}else{cwd.join(output)};
                return crate::replica::delegate(server,agent_id,grant_space,*write,&output);
            }
            if let ConfigCommand::Team {server,email,nickname,agent}=&command {
                return crate::replica::configure_identity(server,email,nickname,agent);
            }
            let store_path = resolve_live_store_path(cli.scope, &cwd)?;
            match command {
                ConfigCommand::Team {..} | ConfigCommand::Delegate {..} | ConfigCommand::Server {..} => unreachable!(),
                ConfigCommand::Show => {
                    config::response(scope_name(store_path.scope), &store_path.path)
                }
                ConfigCommand::Set {
                    graph,
                    trans,
                    office,
                    tutor,
                    book,
                    practice,
                    memory,
                    todo,
                    plan,
                    memory_max_age_days,
                    memory_max_bytes,
                    trans_timeout,
                    trans_args,
                } => {
                    if graph.is_none()
                        && trans.is_none()
                        && office.is_none()
                        && tutor.is_none()
                        && book.is_none()
                        && practice.is_none()
                        && memory.is_none()
                        && todo.is_none()
                        && plan.is_none()
                    {
                        return Err(AppError::new(
                            "invalid_input",
                            "config set requires --graph, --trans, --memory, --todo, --plan, --office, --tutor, --book, or --practice",
                        ));
                    }
                    if office.is_some() && cli.scope != Scope::Global {
                        return Err(AppError::new(
                            "office_config_global_only",
                            "Office capability configuration requires `--scope global`",
                        ));
                    }
                    if (tutor.is_some() || book.is_some() || practice.is_some())
                        && cli.scope != Scope::Global
                    {
                        return Err(AppError::new(
                            "learning_plugin_config_global_only",
                            "Tutor, Book, and Practice capability configuration requires `--scope global`",
                        ));
                    }
                    if trans.is_none() && (trans_timeout.is_some() || !trans_args.is_empty()) {
                        return Err(AppError::new(
                            "invalid_input",
                            "config set requires --trans when using --trans-timeout or --trans-arg",
                        ));
                    }
                    if memory.is_none()
                        && (memory_max_age_days.is_some() || memory_max_bytes.is_some())
                    {
                        return Err(AppError::new(
                            "invalid_input",
                            "config set requires --memory when using memory limits",
                        ));
                    }

                    let graph_setting = graph
                        .as_deref()
                        .map(config::parse_graph_setting)
                        .transpose()?;
                    let trans_setting = match trans {
                        Some(trans) => Some(config::build_trans_settings(
                            &store_path.path,
                            config::parse_trans_setting(&trans)?,
                            trans_timeout,
                            trans_args,
                        )?),
                        None => None,
                    };
                    let office_setting = office
                        .as_deref()
                        .map(config::parse_office_setting)
                        .transpose()?;
                    let tutor_setting = tutor
                        .as_deref()
                        .map(|value| config::parse_capability_setting("tutor", value))
                        .transpose()?;
                    let book_setting = book
                        .as_deref()
                        .map(|value| config::parse_capability_setting("book", value))
                        .transpose()?;
                    let practice_setting = practice
                        .as_deref()
                        .map(|value| config::parse_capability_setting("practice", value))
                        .transpose()?;
                    let memory_setting = match memory {
                        Some(memory) => Some(config::build_memory_settings(
                            &store_path.path,
                            config::parse_memory_setting(&memory)?,
                            memory_max_age_days,
                            memory_max_bytes,
                        )?),
                        None => None,
                    };
                    let todo_setting=todo.as_deref().map(|value|config::parse_capability_setting("todo",value)).transpose()?;
                    let plan_setting=plan.as_deref().map(|value|config::parse_capability_setting("plan",value)).transpose()?;
                    config::update(
                        &store_path.path,
                        config::ConfigPatch {
                            codegraph_executable: None,
                            graph: graph_setting,
                            trans: trans_setting,
                            office: office_setting,
                            tutor: tutor_setting,
                            book: book_setting,
                            practice: practice_setting,
                            memory: memory_setting,
                            todo:todo_setting,
                            plan:plan_setting,
                        },
                    )?;
                    Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let mut response =
                        config::response(scope_name(store_path.scope), &store_path.path)?;
                    if matches!(
                        graph_setting,
                        Some(setting)
                            if setting != config::GraphSetting::Disabled
                                && setting != config::GraphSetting::Inherit
                    )
                    {
                        response["work"] = work::start_graph_projection(
                            scope_name(store_path.scope),
                            &store_path.path,
                        )?["work"]
                            .clone();
                    }
                    Ok(response)
                }
                ConfigCommand::Unset {
                    graph,
                    trans,
                    memory,
                    todo,
                    plan,
                } => {
                    if !graph && !trans && !memory && !todo && !plan {
                        return Err(AppError::new(
                            "invalid_input",
                            "config unset requires --graph, --trans, --memory, --todo, or --plan",
                        ));
                    }
                    config::update(
                        &store_path.path,
                        config::ConfigPatch {
                            codegraph_executable: None,
                            graph: graph.then_some(config::GraphSetting::Inherit),
                            trans: trans.then_some(config::inherit_trans_settings()),
                            office: None,
                            memory: memory.then_some(config::inherit_memory_settings()),
                            todo:todo.then_some(config::inherit_capability_setting()),
                            plan:plan.then_some(config::inherit_capability_setting()),
                            tutor: None,
                            book: None,
                            practice: None,
                        },
                    )?;
                    Store::open(scope_name(store_path.scope), &store_path.path)?;
                    config::response(scope_name(store_path.scope), &store_path.path)
                }
            }
        }
        Command::Trans {
            file,
            output,
            allow_external_source,
        } => {
            changeset::reject_selector(selected_changeset.as_deref(), "trans")?;
            ensure_scope_supported(cli.scope, false, "trans")?;
            let store_path = resolve_live_store_path(cli.scope, &cwd)?;
            trans::run(&store_path, &cwd, &file, &output, allow_external_source)
        }
        Command::Graph { command } => {
            ensure_scope_supported(cli.scope, false, "graph")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                GraphCommand::Related { slug, limit } => {
                    validate_limit(limit)?;
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    to_json(store.graph_related(&slug, limit)?)
                }
                GraphCommand::Explore {
                    identifier,
                    depth,
                    limit,
                    direction,
                    edge_types,
                } => {
                    validate_graph_depth(depth)?;
                    validate_graph_limit(limit)?;
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    match identifier {
                        Some(identifier) => Ok(store.graph_explore(
                            &identifier,
                            depth,
                            limit,
                            direction.as_str(),
                            &edge_types,
                        )?),
                        None => Ok(store.graph_explore_macro(depth, limit, &edge_types)?),
                    }
                }
                GraphCommand::Node { identifier } => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_node(&identifier)?)
                }
                GraphCommand::Neighbors {
                    identifier,
                    limit,
                    direction,
                    edge_types,
                } => {
                    validate_graph_limit(limit)?;
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_neighbors(
                        &identifier,
                        limit,
                        direction.as_str(),
                        &edge_types,
                    )?)
                }
                GraphCommand::Path {
                    from,
                    to,
                    max_depth,
                    limit,
                    direction,
                    edge_types,
                } => {
                    validate_graph_depth(max_depth)?;
                    validate_graph_limit(limit)?;
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_path(
                        &from,
                        &to,
                        max_depth,
                        limit,
                        direction.as_str(),
                        &edge_types,
                    )?)
                }
                GraphCommand::Impact {
                    identifier,
                    max_depth,
                    limit,
                } => {
                    validate_graph_depth(max_depth)?;
                    validate_graph_limit(limit)?;
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_impact(&identifier, max_depth, limit)?)
                }
                GraphCommand::Overview { limit } => {
                    validate_limit(limit)?;
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_overview(limit)?)
                }
                GraphCommand::Status => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_status()?)
                }
                GraphCommand::Verify => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    Ok(store.graph_verify()?)
                }
                GraphCommand::Relation { command } => match command {
                    GraphRelationCommand::Set {
                        from,
                        relation_type,
                        to,
                        provenance,
                        reason,
                        confidence,
                        source_ids,
                    } => {
                        let mut store =
                            Store::open(scope_name(store_path.scope), &store_path.path)?;
                        Ok(store.graph_relation_set(
                            &from,
                            &relation_type,
                            &to,
                            &provenance,
                            &reason,
                            confidence,
                            &source_ids,
                        )?)
                    }
                    GraphRelationCommand::List {
                        from,
                        to,
                        relation_type,
                        limit,
                    } => {
                        validate_limit(limit)?;
                        let store =
                            Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                        Ok(store.graph_relation_list(
                            from.as_deref(),
                            to.as_deref(),
                            relation_type.as_deref(),
                            limit,
                        )?)
                    }
                    GraphRelationCommand::Retract {
                        from,
                        relation_type,
                        to,
                        reason,
                    } => {
                        let mut store =
                            Store::open(scope_name(store_path.scope), &store_path.path)?;
                        Ok(store.graph_relation_retract(&from, &relation_type, &to, &reason)?)
                    }
                },
            }
        }
        Command::Weight { command } => {
            ensure_scope_supported(cli.scope, false, "weight")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            match command {
                WeightCommand::List { target, identifier } => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    to_json(store.retrieval_weight_list(target.as_str(), &identifier)?)
                }
                WeightCommand::Set {
                    target,
                    identifier,
                    value,
                    reason,
                    provenance,
                } => {
                    let value = value.parse::<i32>().map_err(|_| {
                        AppError::new("invalid_weight", "weight must be one of -2, -1, 1, or 2")
                    })?;
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.retrieval_weight_set(
                        target.as_str(),
                        &identifier,
                        value,
                        &reason,
                        provenance.as_str(),
                    )?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                WeightCommand::Clear {
                    target,
                    identifier,
                    provenance,
                } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.retrieval_weight_clear(
                        target.as_str(),
                        &identifier,
                        provenance.as_str(),
                    )?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                WeightCommand::Feedback {
                    target,
                    identifier,
                    query,
                    signal,
                    reason,
                    provenance,
                } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.retrieval_feedback_set(
                        target.as_str(),
                        &identifier,
                        &query,
                        signal.value(),
                        &reason,
                        provenance.as_str(),
                    )?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
                WeightCommand::FeedbackClear {
                    target,
                    identifier,
                    query,
                    provenance,
                } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.retrieval_feedback_clear(
                        target.as_str(),
                        &identifier,
                        &query,
                        provenance.as_str(),
                    )?;
                    materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                    to_json(response)
                }
            }
        }
        Command::Maintenance { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "maintenance")?;
            ensure_scope_supported(cli.scope, false, "maintenance")?;
            let store_path = resolve_live_store_path(cli.scope, &cwd)?;
            match command {
                MaintenanceCommand::Materialize => work::start_materialize(&store_path),
                MaintenanceCommand::Reindex => work::start_reindex(&store_path),
                MaintenanceCommand::Compact => work::start_compact(&store_path),
            }
        }
        Command::Checkpoint { command } => {
            changeset::reject_selector(selected_changeset.as_deref(), "checkpoint")?;
            ensure_scope_supported(cli.scope, false, "checkpoint")?;
            let store_path = resolve_live_store_path(cli.scope, &cwd)?;
            match command {
                CheckpointCommand::Create { name } => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    to_json(store.checkpoint_create(&name)?)
                }
                CheckpointCommand::List => {
                    let store =
                        Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                    to_json(store.checkpoint_list()?)
                }
                CheckpointCommand::Restore { name } => {
                    let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                    let response = store.checkpoint_restore(&name)?;
                    let graph_work = work::start_graph_projection(
                        scope_name(store_path.scope),
                        &store_path.path,
                    )
                    .map(|response| Some(response["work"].clone()))
                    .or_else(|error| {
                        if error.code == "graph_disabled" {
                            Ok(None)
                        } else {
                            Err(error)
                        }
                    });
                    let graph_recovery_command = || {
                        config::resolve(scope_name(store_path.scope), &store_path.path)
                            .ok()
                            .and_then(|current| match current.setting {
                                config::GraphSetting::Disabled => None,
                                config::GraphSetting::Grafeo => Some("grafeo"),
                                config::GraphSetting::Surrealdb => Some("surrealdb"),
                                config::GraphSetting::Inherit => {
                                    unreachable!("resolved graph setting")
                                }
                            })
                            .map_or_else(
                                || {
                                    format!(
                                        "lwc --scope {} config show",
                                        scope_name(store_path.scope),
                                    )
                                },
                                |engine| {
                                    format!(
                                        "lwc --scope {} config set --graph {}",
                                        scope_name(store_path.scope),
                                        engine,
                                    )
                                },
                            )
                    };
                    let materialized = store.materialize();
                    let graph_work = match (graph_work, materialized) {
                        (Ok(graph_work), Ok(_)) => graph_work,
                        (Ok(graph_work), Err(error)) => {
                            return Err(AppError::new(
                                "checkpoint_restored_materialization_failed",
                                format!(
                                    "checkpoint restored canonically but Markdown materialization failed: {error}"
                                ),
                            )
                            .with_details(json!({
                                "checkpoint_restored": true,
                                "checkpoint": name,
                                "safety_checkpoint": response.safety_checkpoint,
                                "graph_work": graph_work,
                                "cause": error.code,
                                "recovery_command": format!(
                                    "lwc --scope {} maintenance materialize",
                                    scope_name(store_path.scope),
                                ),
                            })));
                        }
                        (Err(error), Ok(_)) => {
                            return Err(AppError::new(
                                "graph_projection_failed",
                                "checkpoint restored canonically but graph Work could not be queued",
                            )
                            .with_details(json!({
                                "checkpoint_restored": true,
                                "checkpoint": name,
                                "safety_checkpoint": response.safety_checkpoint,
                                "cause": error.code,
                                "recovery_command": graph_recovery_command(),
                            })));
                        }
                        (Err(graph_error), Err(materialize_error)) => {
                            return Err(AppError::new(
                                "checkpoint_restored_projection_failed",
                                "checkpoint restored canonically but graph and Markdown projections failed",
                            )
                            .with_details(json!({
                                "checkpoint_restored": true,
                                "checkpoint": name,
                                "safety_checkpoint": response.safety_checkpoint,
                                "graph_cause": graph_error.code,
                                "materialize_cause": materialize_error.code,
                                "recovery_commands": [
                                    format!(
                                        "lwc --scope {} maintenance materialize",
                                        scope_name(store_path.scope),
                                    ),
                                    graph_recovery_command(),
                                ],
                            })));
                        }
                    };
                    let mut response = to_json(response)?;
                    if let Some(graph_work) = graph_work {
                        response["graph_work"] = graph_work;
                    }
                    Ok(response)
                }
            }
        }
        Command::Search {
            query,
            target,
            granularity,
            group_by,
            kinds,
            limit,
            record,
            explain,
        } => {
            require_text("query", &query)?;
            validate_limit(limit)?;
            for kind in &kinds {
                require_text("kind", kind)?;
            }
            if matches!(target, SearchTarget::Source) && !kinds.is_empty() {
                return Err(AppError::new(
                    "invalid_input",
                    "--kind filters Wiki pages and cannot be combined with --type source",
                ));
            }
            let mode = match target {
                SearchTarget::Auto => SearchMode::Auto,
                SearchTarget::Page => SearchMode::Page,
                SearchTarget::Source => SearchMode::Source,
                SearchTarget::All => SearchMode::All,
            };
            let granularity = match granularity {
                SearchGranularityArg::Document => SearchGranularity::Document,
                SearchGranularityArg::Passage => SearchGranularity::Passage,
                SearchGranularityArg::Sentence => SearchGranularity::Sentence,
                SearchGranularityArg::All => SearchGranularity::All,
            };
            let grouping = match group_by {
                SearchGroupArg::Auto if granularity == SearchGranularity::All => {
                    SearchGrouping::Document
                }
                SearchGroupArg::Auto | SearchGroupArg::None => SearchGrouping::None,
                SearchGroupArg::Document if granularity == SearchGranularity::All => {
                    SearchGrouping::Document
                }
                SearchGroupArg::Document => {
                    return Err(AppError::new(
                        "invalid_input",
                        "--group-by document requires --granularity all",
                    ));
                }
            };
            let options = SearchOptions {
                mode,
                granularity,
                grouping,
                kinds,
                explain,
            };
            let paths =
                resolve_effective_read_store_paths(cli.scope, &cwd, selected_changeset.as_deref())?;
            let mut stores = if record {
                paths
                    .into_iter()
                    .map(|store_path| Store::open(scope_name(store_path.scope), &store_path.path))
                    .collect::<Result<Vec<_>>>()?
            } else {
                paths
                    .into_iter()
                    .map(|store_path| open_query(&store_path))
                    .collect::<Result<Vec<_>>>()?
            };
            let mut results = Vec::new();
            for store in &stores {
                results.extend(store.search_with_options(&query, limit, &options)?.results);
            }
            if record {
                for store in &mut stores {
                    store.record_search(&query, limit)?;
                    materialize_wiki_if_live(store, selected_changeset.as_deref())?;
                }
            }
            results.sort_by(|left, right| {
                search_type_priority(&left.result_type, mode)
                    .cmp(&search_type_priority(&right.result_type, mode))
                    .then_with(|| left.rank.total_cmp(&right.rank))
                    .then_with(|| scope_priority(&left.scope).cmp(&scope_priority(&right.scope)))
                    .then_with(|| left.result_type.cmp(&right.result_type))
                    .then_with(|| left.identifier.cmp(&right.identifier))
            });
            results.truncate(limit);
            Ok(json!({"results": results}))
        }
        Command::Span { command } => {
            ensure_scope_supported(cli.scope, false, "span")?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            let store = open_query(&store_path)?;
            match command {
                SpanCommand::Get { identifier } => {
                    require_text("identifier", &identifier)?;
                    to_json(store.span_get(&identifier)?)
                }
                SpanCommand::Expand {
                    identifier,
                    before,
                    after,
                    children,
                } => {
                    require_text("identifier", &identifier)?;
                    if before > 20 || after > 20 {
                        return Err(AppError::new(
                            "invalid_limit",
                            "before and after must not exceed 20",
                        ));
                    }
                    if !(1..=200).contains(&children) {
                        return Err(AppError::new(
                            "invalid_limit",
                            "children must be between 1 and 200",
                        ));
                    }
                    to_json(store.span_expand(&identifier, before, after, children)?)
                }
            }
        }
        Command::Context { limit } => {
            validate_limit(limit)?;
            let paths =
                resolve_effective_read_store_paths(cli.scope, &cwd, selected_changeset.as_deref())?;
            let mut stores = Vec::new();
            for store_path in paths {
                let store = open_query(&store_path)?;
                stores.push(store.context_store(limit)?);
            }
            Ok(json!({"stores": stores}))
        }
        Command::Lint {
            limit,
            offset,
            record,
        } => {
            ensure_scope_supported(cli.scope, false, "lint")?;
            validate_limit(limit)?;
            validate_offset(offset)?;
            if let Some(name) = selected_changeset.as_deref() {
                if record {
                    return Err(AppError::new(
                        "changeset_record_unsupported",
                        "changeset overlay lint cannot be recorded in the sparse draft",
                    ));
                }
                let live = resolve_live_store_path(cli.scope, &cwd)?;
                return to_json(changeset::lint(&live, name, limit, offset)?);
            }
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            if record {
                let mut store = Store::open(scope_name(store_path.scope), &store_path.path)?;
                let response = store.lint(limit, offset)?;
                store.record_lint(response.total)?;
                materialize_wiki_if_live(&mut store, selected_changeset.as_deref())?;
                to_json(response)
            } else {
                let store = Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
                to_json(store.lint(limit, offset)?)
            }
        }
        Command::Log { limit } => {
            ensure_scope_supported(cli.scope, false, "log")?;
            validate_limit(limit)?;
            let store_path =
                resolve_effective_store_path(cli.scope, &cwd, selected_changeset.as_deref())?;
            let store = Store::open_for_read(scope_name(store_path.scope), &store_path.path)?;
            to_json(store.log(limit)?)
        }
    }?;
    if let Some(database) = shared_database && result.is_object() {
        if let Some(project) = result.get_mut("project").filter(|v| v.is_object()) {
            project["wiki_selection"] = json!("explicit_shared_read_only");
            project["wiki_owner_head"] = json!(crate::agent::worktree_head(database.parent().and_then(std::path::Path::parent)));
            project["memory_access"]["write"] = json!("unavailable");
            project["memory_access"]["basis"] = json!("explicit_read_only_binding");
            project["remember_entrypoint"] = Value::Null;
        }
        result["wiki_binding"] = json!({"database": database, "access": "read_only"});
    }
    Ok(result)
}

fn supports_space(command:&Command)->bool {
    matches!(command,
            Command::Ledger {..} | Command::Receipt {..} | Command::VersionMatrix {..} |
            Command::Doctor {..} | Command::Storage {..} | Command::Discussion {..} | Command::View {..} | Command::Changeset {..} | Command::Work {..} |
            Command::Schema {..} | Command::Purpose {..} | Command::Source {..} |
            Command::Page {..} | Command::Tag {..} | Command::Todo {..} | Command::Plan {..} |
            Command::Compress {..} | Command::Merge {..} | Command::Load {..} | Command::Ingest {..} |
            Command::Remember {..} | Command::Memory {..} | Command::Graph {..} |
            Command::Weight {..} | Command::Maintenance {..} | Command::Checkpoint {..} |
            Command::Search {..} | Command::Span {..} | Command::Context {..} |
            Command::Lint {..} | Command::Log {..} |
            Command::Agent {command:AgentCommand::Hook {..}}
        )
}
