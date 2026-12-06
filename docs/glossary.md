# Glossary

One concept, one word. This file owns the words; `.claude/rules/naming.md` owns the form they take in
code. To name a new concept, add it here first.

Multica's words are used as Multica uses them, so a reader moves between Multica and Steprail without
translating. `run` is the one exception; its row says why.

The `Avoid` column lists words that name the same concept and must not appear in identifiers.
`cargo xtask check` refuses them (§ What the check reads); prose is held by review.

## Platform

| 한국어 | English | In code | Meaning | Avoid |
|---|---|---|---|---|
| Multica | Multica | `multica` | The platform Steprail runs on. It owns issues, agents, runs, sign-in, notifications and the screens the team shares. | |
| 이슈 | issue | `issue` | Multica's unit of work: what people write, assign to an agent and move through statuses. | |
| 이슈 키 | issue key | `IssueKey` | What people read and type for an issue, such as `APP-12`: Multica's `identifier`. A local session's branch is named for it. | |
| 이슈 번호 | issue number | `IssueNumber` | The number an issue's key ends with: Multica's `number`. A workspace numbers its issues upward as they are created, so no two share one and the lower was created first. | |
| 에이전트 | agent | `agent` | A Multica agent: what an issue is assigned to, with the runtime it runs on. Not the agent CLI. | |
| 스쿼드 | squad | `squad`, `SquadId` | A group of Multica agents with a leader. An issue assigned to a squad is taken by its leader. | |
| 에이전트 CLI | agent CLI | `AgentCli` | The coding agent command line a run starts or a person opens: Claude Code or Codex, as the runtime profile's protocol family (`claude`, `codex`) names it, and as it names itself to the step tools when it calls them. | |
| 에이전트 세션 | agent session | `session` | The id an agent CLI gives the step tools for the session they serve, the `session_id` its telemetry carries. Claude Code gives it in `CLAUDE_CODE_SESSION_ID`; Codex gives none. | |
| 멤버 | member | `member` | A person in a Multica workspace, and the `actor_type` Multica records for what a person does, with their user id (`UserId`) as the actor. The other actor types are `agent` and `system`. | |
| 상태 | status | `status` | The column an issue is in on Multica's board. A change of it is a timeline activity (`status_changed`) with its actor. | |
| 상태 카탈로그 | status catalog | `StatusCatalog` | A workspace's statuses, each with its category: unstarted, started, done or closed. The built-in ones are fixed; owners and admins add custom ones. `multica issue-status list` reads it. | |
| 차단 이슈 | blocker | `Blocker` | An issue another one waits on, set by hand (`--blocked-by`) or by an earlier stage among a parent's sub-issues. Multica starts no run of the waiting issue until its blockers are finished or dropped; the wait itself is the blocking relation (차단 관계). | |
| 기다리는 이슈 | dependent | `Dependent` | An issue that waits on another: the other end of a blocker. Multica names an issue's dependents only when the issue is read by itself (`multica issue get`), and leaves them out when it could not read them. | |
| 타임라인 | timeline | `timeline` | An issue's history in Multica: its comments and activities, each with who did it (`actor_type`, `actor_id`) and when. `multica issue timeline` reads it. | |
| 문서 | doc | `Doc`, `DocId` | A Multica doc: a Markdown page of the workspace, not of a project, kept with its revisions. Every member reads it; a guest does not. A write names the revision it was made from and notifies nobody. | |
| 공개 범위 | visibility | `Visibility` | Who can see a Multica project: the whole workspace (`workspace`) or only the members it is shared with (`private`). | |
| 데몬 | daemon | `daemon` | The Multica process on a machine that takes runs for the runtimes there and starts their commands. | worker |
| 데몬 소유자 | daemon owner | `owner` | The person whose machine and Multica sign-in a daemon runs on, and who owns the runtimes it registers. A run there uses that machine, its agent CLI subscriptions and its forge credentials. | |
| 런타임 프로필 | runtime profile | `runtime_profile` | Multica's registration of a command that daemons start for agents, in one protocol family. Steprail's wrappers are registered as custom runtime profiles. | |
| 실행 | run | `run`, `Run` | One execution of an agent on an issue. Multica calls it a task (`MULTICA_TASK_ID`); here it is a run, because "task" reads as the work itself, which is the issue. | task |
| 플러그인 브리지 | plugin bridge | | The API a Multica plugin's panel calls (`/api/plugin-bridge/v1`). It records what it is asked as a member even when asked with a run token, so nothing written through it counts as a person's act. | |
| 저장소 | repository | `repo`, `Repository`, `RepositoryIdentity` | A git repository a project lists as a `github_repo` resource, with the ref the project pins, if any. Two URLs name one repository when Multica's rule makes them one, and a checkout's repository is its `origin`'s. | |
| 작업 폴더 | workdir | `workdir` | The folder a daemon prepares for a run: the agent CLI starts there and the repository is checked out inside it. Later runs on the same issue reuse it. | |
| 실행 토큰 | run token | `run_token` | The `mat_` token Multica gives a run in `MULTICA_TOKEN`. Through the App API, Multica records what it writes as the run's agent. The sandbox leaves it to the agent. | |
| 앱 API | App API | | The HTTP API Multica's apps and the `multica` CLI call. Multica does not version it, so Steprail reaches it only through the `multica` CLI. | |

## Parts

| 한국어 | English | In code | Meaning | Avoid |
|---|---|---|---|---|
| Steprail | Steprail | `steprail` | What this repository builds: the step tools and the wrappers that make the changes agents leave in a repository trustworthy, on Multica. | |
| 로컬 세션 | local session | `local_session` | A Claude Code or Codex session a person opens at the root of their own checkout, where the repository's harness applies. Its step tools link it to an issue and write to Multica as that person. Where people work. | |
| 래퍼 | wrapper | `wrapper`, `steprail-claude`, `steprail-codex` | The command a custom runtime profile names, one per agent CLI. In a run it checks out the repository, prepares the sandbox and starts the agent CLI at the checkout's root; outside a run it is the agent CLI unchanged. | |
| 스모크 시험 | smoke test | `smoke`, `steprail-smoke` | The command a team runs as a member against its Multica deployment, to check the server behaviours approvals and the step tools rely on without starting an agent CLI. | |
| 샌드박스 | sandbox | `sandbox` | The agent CLI's own sandbox, as the wrapper sets it for a run: its commands write only in the workdir, the temporary folder and the writable paths, never in a git directory, and read none of the hidden identities. A command it blocks reruns outside it only when the reviewer allows. | |
| 리뷰어 | reviewer | | What judges a command the agent asks to rerun outside the sandbox in a run: Codex's automatic review, or Claude Code's auto mode classifier. The wrappers turn it on so that no such request reaches the daemon, which grants every one. | |
| 단계 | step | `step` | One step of the plan a run follows. The agent ends it by calling the step tools. Not a milestone of building Steprail. | |
| 단계 도구 | step tools | `step_tools` | The MCP server the agent CLI starts, in a local session or a run, outside any sandbox. It links the session to an issue and posts its plan revisions, and at each step boundary checks, commits, pushes and reports the step. | |
| 저장소 계약 | repository contract | `steprail.toml`, `RepoContract` | What a repository declares in `steprail.toml` for Steprail to follow, such as its setup commands, checks and approval rules. It is read at the base commit, so a branch's own changes widen nothing. | |
| 기준 커밋 | base commit | `base_commit` | The commit on the base branch that a run's branch started from. The repository contract is read there, so a run's own changes to it widen nothing. | |
| 기준 브랜치 | base branch | `base_branch`, `BaseBranch` | The branch an issue branch starts on and its pull request goes into: the branch the issue's project pins the repository to, or else the remote's default branch. | |
| 준비 명령 | setup command | `setup`, `SetupCommand` | A command the repository contract declares to prepare a fresh checkout, such as installing dependencies. The wrapper runs it outside the sandbox before the agent CLI starts. | |
| 쓰기 경로 | writable path | `WritablePath`, `[[writable]]` | A path outside the workdir and the temporary folder that the agent CLI's commands may write without the reviewer, such as a tool's cache, as the repository contract declares it. | |
| 가려 둔 신원 | hidden identities | `hidden` | The credentials the sandbox keeps the agent CLI from reading, such as the sign-ins of clouds, clusters and secret stores, the agent CLIs' own keys and the daemon owner's Multica sign-in. Forge credentials and the run token are not among them. | |
| 호스트 명령 | host command | `HostCommand`, `[[host_commands]]`, `run_host_command` | A command the repository contract declares by name, which the agent asks the step tools to run at the checkout's root outside any sandbox, for work the sandbox does not let it do, such as browser tests. It takes no arguments. | |
| 검사 | check | `Check`, `[[checks]]` | A command from the repository contract whose exit status says whether the work holds. The step tools run it outside the sandbox, before each step commit and before a pull request, or only before a pull request, as its `when` says. | |
| 공개 계약 | public contract | `contract` | A format Steprail versions because something built apart from it reads or writes it: harness tools read the repository contract's schema and the trailers' form, the repository's commands write the picture manifest and the roadmap items, and its tooling reads the publish and work reports. | |
| 트레일러 | trailers | `StepTrailers`, `Steprail-<Concept>` | The git trailers the step tools add to every commit they make, naming its issue, its plan revision and, when the repository requires one, that revision's approval, so git keeps them without Multica. Their form is a public contract. | |
| 저장소 트레일러 | repository trailer | `RepositoryTrailer` | A trailer the repository's own commit conventions require, such as `Signed-off-by`, which the agent hands to `finish_step` and the step tools write after their own. A key beginning with `Steprail-` is refused. | |
| 이슈 브랜치 | issue branch | `issue_branch` | The remote branch an issue's step commits go on: the branch the session names, else `steprail/<issue key>`, which the issue records in `steprail.branch` with its repository. A local session checks it out; a run follows it on its own branch. One branch holds one unfinished issue. | |
| 작성자 | writer | `Writer` | The identity the step tools write as: the member signed in to `multica` in a local session, the run's agent in a run. It writes an issue branch only while the issue is unfinished and assigned to it, or to a squad it belongs to. | |
| 쌓기 | stacking | `stacking`, `Stacking` | What the step tools do when the remote's issue branch holds commits a checkout lacks: they rebase its unpushed commits onto them, and push only once the checks pass on the combined work. Commits that conflict are not pushed. | |
| 단계 커밋 | step commit | `step_commit` | The commit the step tools make for a step once its checks pass, carrying the trailers. | |
| 밖의 커밋 | outside commit | `outside_commits` | A commit on a branch since its issue's last step commit that the step tools did not make, known by having no trailers. Nothing refuses it; the next step report lists it. | |
| 단계 보고 | step report | `StepReport` | What the step tools post on the issue once a step is committed: the step, its checks, its commit and the plan revision it was made under, with what other unfinished issues touch too. It ends with a `step-report` marker. | |
| 증거 | evidence | `evidence` | What the step tools record of a commit for people to see, as the repository contract's evidence commands produce it. | |
| 사진 | picture | `Picture` | One image of one place in one state, as the repository's evidence command lists it. | screenshot |
| 사진 목록 | picture manifest | `PictureManifest` | The list an evidence command writes beside its images. A public contract. | |
| 사진 비교 | picture comparison | `PictureComparison` | Each place and state pictured at the base commit and at a step commit, side by side, marked same, changed, added or removed by the pictures' hashes. | |
| 진행 중인 작업 | work in flight | `in_flight` | The unfinished issues, with their assignees, statuses, blockers and latest plan revisions, gathered when asked: beside an issue, the others of its project and repository with what they share with it; across a workspace, every project's. Who works on what stays Multica's assignment. | |
| 스냅숏 | snapshot | `Snapshot`, `steprail publish` | What a checkout last published of its issue's work with `steprail publish`, kept in the issue's metadata `steprail.snapshot`: the paths it changed, or how many, and its scopes, valid until the time its publisher gave. Nothing approves or refuses by it. | |
| 게시 결과 | publish report | `PublishReport` | What `steprail publish --format json` prints for the repository's tooling: what the publish did in each worktree, and why. A public contract. | |
| 작업 동사 | work verb | `steprail work`, `Verb` | One of `steprail work start`, `review`, `wait`, `note`, `land` and `drop`, which a repository's tooling calls as a branch's work changes stage: it moves the issue the branch records to the stage's status and leaves at most one comment, once for the same values. | |
| 작업 결과 | work report | `WorkReport` | What `steprail work --format json` prints for the repository's tooling: what the call did to the issue the branch records, or why it wrote nothing. A public contract. | |
| 로드맵 항목 | roadmap item | `RoadmapItem`, `[roadmap]` | One piece of work a repository's roadmap plans, as the command its contract declares prints it under a key the repository keeps. `steprail roadmap` keeps an issue for each, which the work becomes or goes under. | |
| 항목 이슈 | item issue | `item_issue` | The issue `steprail roadmap` keeps for a roadmap item, recording its key. Its title and description follow the roadmap until it records a branch. Steprail closes it when the roadmap says it was done or dropped, or once all its sub-issues are finished, and reopens it if an undone item comes back. | |
| 브랜치 사실 | branch facts | `BranchFacts`, `[branches]` | What a repository's branches command prints for each branch its unfinished issues record: that the work is under way, in review, waiting, landed or dropped, or that it cannot tell. `steprail branches` brings each branch's issue there as the work verbs would. A public contract. | |
| 범위 | scope | `Scope`, `[scopes]` | A name the repository's scopes command prints for the work a checkout holds, such as an API or a migration chain. The repository decides what one means. | |
| 예정 범위 | planned scopes | `PlannedScopes`, `--planned` | The scopes an issue's work plans to touch, declared on the issue before it changes them and kept in its metadata until declared again. Compared beside a snapshot's scopes and told apart from them. | |
| 범위 접두 | scope prefix | `ScopePrefix`, `prefixes` | A beginning a scope may have, as the repository contract at the base commit declares under `[scopes]`. A publish whose scopes command prints a scope with none of them writes nothing, so a branch cannot widen them alone. | |
| 범위 알림 | scope notice | `scope_notice`, `Notice` | The comment a publish puts on another unfinished issue, other than its parent or sub-issues, whose snapshot names scopes its issue's does, with when each issue first named each. It opens with `/note`, claims a scope for neither, and is withdrawn once they share none. | |
| 겹침 | overlap | `Overlap` | A path this issue's branch and another unfinished issue of the same repository, other than its parent or sub-issues, have both changed since their base commits, pushed or published. A fact, not a prediction of a conflict; it refuses nothing. | |
| 풀 리퀘스트 | pull request | `PullRequest`, `[pull_request]` | The review request for an issue branch, which the step tools open or update with the command the repository contract declares when the agent hands the work over (`open_pull_request`). Steprail never merges it. | pr |
| 검토 요약 | review summary | `PullRequestReport`, `Review` | What the step tools post on the issue when they open or update its pull request: its URL, its commits with the plan revision each was made under, the plan's approval and the checks. It ends with a `pull-request` marker. | |
| 새 댓글 | new comments | `new_comments` | The comments on a linked issue, on the item issue it goes under and in the threads of its questions that a checkout has not read, other than Steprail's own reports and records. The checkout keeps a read position per issue in its git common directory, so each is read once. | |
| 문의 | question | `Question`, `ask_issue`, `steprail ask` | A comment the step tools put on another issue for the linked one, asking for answers in its thread. It is recorded on the asking issue, whose checkouts read the answers as new comments. | |
| 플랜 리비전 | plan revision | `PlanRevision` | One version of the plan an issue's work follows: a comment the step tools post on the issue, carrying the relations it names and what changed from the version before. A newer one replaces it. | |
| 관계 | relation | `Relation`, `related=` | What a plan revision says of another issue: it depends on it (`depends_on`), may conflict with it (`conflicts_with`) or does the same work (`duplicates`). The step tools record each in Multica once, as a blocker or a comment. | |
| 요구사항 | requirements | `Requirements` | What an issue's description says the work must do. A plan revision records the SHA-256 digest of the description it answers, and an approval lapses when the description no longer matches it. | |
| 요구사항 출처 | requirement sources | `Sources`, `[requirements]` | The files where a repository keeps what the work must do, beside the issue's description, as the command its contract declares prints them. A plan revision records their digest, and an approval lapses when it changes. | |
| 승인 | approval | `approval` | A member's move of an issue out of `backlog` after a plan revision, by a member who did not post it and is not the identity the step tools write as. It lapses when the plan or the description changes after it, or the issue returns to backlog. | |

## What the check reads

`cargo xtask check` parses each `.rs` file under `crates/` and `xtask/` with `syn` and splits every name
the code declares (items, fields, variants, bindings, and what an import renames to) into words on `_`
and case changes. A word in an `Avoid` cell fails the check. Paths, imports, method calls and field
accesses only refer to names declared elsewhere, so another crate's names are never refused; this
repository's are read where they are declared. Comments, string literals and macro bodies are not read.
A forbidden word inside a longer word (`xtask`) passes, and so does a synonym nobody listed.
