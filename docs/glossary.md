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
| 에이전트 | agent | `agent` | A Multica agent: what an issue is assigned to, with the runtime it runs on. Not the agent CLI. | |
| 스쿼드 | squad | `squad`, `SquadId` | A group of Multica agents with a leader. An issue assigned to a squad is taken by its leader. | |
| 에이전트 CLI | agent CLI | `AgentCli` | The coding agent command line a run starts or a person opens: Claude Code or Codex, as the runtime profile's protocol family (`claude`, `codex`) names it, and as it names itself to the step tools when it calls them. | |
| 에이전트 세션 | agent session | `session` | The id an agent CLI gives the step tools for the session they serve, which its telemetry carries as `session_id`. Claude Code gives it as `CLAUDE_CODE_SESSION_ID`; Codex gives none. A step report's marker names it, so the session's usage can be found for the issue. | |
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
| 저장소 | repository | `repo`, `Repository` | A git repository a project lists as a `github_repo` resource: its URL, and the ref the project pins, if any. A run checks it out with `multica repo checkout`. | |
| 작업 폴더 | workdir | `workdir` | The folder a daemon prepares for a run: the agent CLI starts there and the repository is checked out inside it. Later runs on the same issue reuse it. | |
| 실행 토큰 | run token | `run_token` | The `mat_` token Multica gives a run in `MULTICA_TOKEN`. Through the App API, Multica records what it writes as the run's agent. The sandbox leaves it to the agent. | |
| 앱 API | App API | | The HTTP API Multica's apps and the `multica` CLI call. Multica does not version it, so Steprail reaches it only through the `multica` CLI. | |

## Parts

| 한국어 | English | In code | Meaning | Avoid |
|---|---|---|---|---|
| Steprail | Steprail | `steprail` | What this repository builds: the step tools and the wrappers that make the changes agents leave in a repository trustworthy, on Multica. | |
| 로컬 세션 | local session | `local_session` | A Claude Code or Codex session a person opens at the root of their own checkout, where the repository's harness applies. Its step tools link it to an issue and write to Multica as that person. Where people work. | |
| 래퍼 | wrapper | `wrapper`, `steprail-claude`, `steprail-codex` | The command a custom runtime profile names, one per agent CLI. In a run it checks out the repository, prepares the sandbox and then starts the agent CLI at the checkout's root: `steprail-claude` becomes Claude Code, and `steprail-codex` stays between the daemon and Codex to open Codex's threads there. Outside a run, such as a daemon's version probe, it is the agent CLI unchanged. | |
| 스모크 시험 | smoke test | `smoke`, `steprail-smoke` | The command a team runs against its Multica deployment, as a member, to check the server behaviours approvals and the step tools rely on. It needs a daemon with a runtime profile naming `steprail-smoke`, that runtime's agent and a project, and starts no agent CLI. | |
| 샌드박스 | sandbox | `sandbox` | The agent CLI's own sandbox, as the wrapper sets it for a run. Its commands and file tools write only in the workdir, the temporary folder and the writable paths, and read none of the hidden identities. The agent cannot write the repository's git directory, so only the step tools commit. | |
| 단계 | step | `step` | One step of the plan a run follows. The agent ends it by calling the step tools. Not a milestone of building Steprail. | |
| 단계 도구 | step tools | `step_tools` | The MCP server the agent CLI starts, in a local session or a run, outside any sandbox. It links the session to an issue and posts the plan revisions there, and at each step boundary the agent calls it to run the repository's checks, commit the step, push it and report to the issue. | |
| 저장소 계약 | repository contract | `steprail.toml`, `RepoContract` | What a repository declares for Steprail to follow: its setup commands, writable paths, checks, evidence, pull request and approval rules. Read at the base commit a run's branch started from, never from the run's own changes. | |
| 기준 커밋 | base commit | `base_commit` | The commit on the base branch that a run's branch started from. The repository contract is read there, so a run's own changes to it widen nothing. | |
| 기준 브랜치 | base branch | `base_branch`, `BaseBranch` | The branch the issue's project pins its repository to, when that is a branch of the remote, and else the remote's default branch, as `origin/HEAD` records it or else the remote names it. An issue branch starts on it, its base commit is on it, and its pull request goes into it. | |
| 준비 명령 | setup command | `setup`, `SetupCommand` | A command the repository contract declares to prepare a fresh checkout, such as installing dependencies. The wrapper runs it outside the sandbox before the agent CLI starts. | |
| 쓰기 경로 | writable path | `WritablePath`, `[[writable]]` | A path outside the workdir and the temporary folder that the agent CLI's commands may write, such as a tool's cache, as the repository contract declares it. | |
| 가려 둔 신원 | hidden identities | `hidden` | What the sandbox keeps the agent CLI from reading: the credential files and variables of shells, clouds, clusters, container registries and secret stores, the agent CLIs' own sign-ins and keys, and the daemon owner's Multica sign-in (`~/.multica`). Forge and package registry credentials and the run token are not among them. | |
| 검사 | check | `Check`, `[[checks]]` | A command from the repository contract whose exit status says whether the work holds. The step tools run it outside the sandbox, before each step commit and before a pull request, or only before a pull request, as its `when` says. | |
| 공개 계약 | public contract | `contract` | A format Steprail versions because something built apart from it reads or writes it: harness tools read the repository contract's schema and the trailers' form. | |
| 트레일러 | trailers | `StepTrailers`, `Steprail-<Concept>` | The git trailers the step tools add to every commit they make, so git keeps which issue and plan revision the commit was made for and, when the repository requires approval, who approved that revision and when: by Multica's ids, and by what people read without Multica. They copy the approval; it is judged from the timeline. Their form is a public contract. | |
| 저장소 트레일러 | repository trailer | `RepositoryTrailer` | A trailer the repository's own commit conventions require, such as `Signed-off-by` or `Co-authored-by`. The agent hands it to `finish_step` as a key and a one-line value, and the step tools write it in the message's last paragraph after their own trailers, where the repository's hooks read it. A key beginning with `Steprail-` is refused. | |
| 이슈 브랜치 | issue branch | `issue_branch` | The branch an issue's step commits go on, in a local session and in a Multica run alike, so that each continues what the other pushed. The issue records it in its metadata `steprail.branch` when a session or a run first links to it, and keeps it: the branch the session names, else `steprail/<issue key>`. A local session is linked to the unfinished issue that records the branch it is on. One branch holds one unfinished issue, and the base branch is none's. | |
| 단계 커밋 | step commit | `step_commit` | The commit the step tools make for a step once its checks pass, carrying the trailers. | |
| 밖의 커밋 | outside commit | `outside_commits` | A commit on a branch since its issue's last step commit that the step tools did not make, known by having no trailers. Nothing refuses it; the next step report lists it. | |
| 단계 보고 | step report | `StepReport` | What the step tools post on the issue once a step is committed: the step, its checks, its commit, the plan revision it was made under, whether it was pushed, the agent CLI that ended it, the outside commits before it, the overlaps with other unfinished issues, and the picture comparison when the repository contract declares a pictures command. It ends with a marker naming the commit, its base commit, how its pictures went and, when the agent CLI named itself, that agent CLI and its agent session. | |
| 증거 | evidence | `evidence` | What the step tools record of a commit for people to see, as the repository contract's evidence commands produce it. | |
| 사진 | picture | `Picture` | One image of one place in one state, as the repository's evidence command lists it. | screenshot |
| 사진 목록 | picture manifest | `PictureManifest` | The list an evidence command writes beside its images. A public contract. | |
| 사진 비교 | picture comparison | `PictureComparison` | Each place and state pictured at the base commit and at a step commit, side by side, marked same, changed, added or removed by the pictures' hashes. | |
| 진행 중인 작업 | work in flight | `in_flight` | The unfinished issues, each with its assignee, status, blockers and latest plan revision. Beside an issue it is the other issues of its Multica project, with their priority and overlaps, and the issues outside the project that a blocker ties to it, without paths; across a workspace it is the issues of every project or of the projects named, with whether each latest plan revision is approved and how the last run ended. It is gathered when asked, by the step tools or by `steprail work-in-flight`; who works on what is Multica's assignment, not a claim Steprail keeps. | |
| 겹침 | overlap | `Overlap` | A path that this issue's branch and the branch another unfinished issue records have both changed since their base commits. A fact, not a prediction of a conflict; it refuses nothing. | |
| 풀 리퀘스트 | pull request | `PullRequest`, `[pull_request]` | The review request for an issue branch. When the agent hands the issue's work over for review (`open_pull_request`), the step tools run every check and the command the repository contract declares, which opens it or updates the open one, and post a review summary on the issue: its URL, the commits it holds with the plan revision each step was made under, the latest plan revision's approval, and the checks. Steprail never merges it. | pr |
| 검토 요약 | review summary | `PullRequestReport`, `Review` | What the step tools post on the issue when they open or update its pull request, ending with a `pull-request` marker: its URL, the commits it holds with the plan revision each step was made under, the latest plan revision's approval, what the last step report says of the pictures, and the checks. The work in flight reads an issue's review from its latest one. | |
| 새 댓글 | new comments | `new_comments` | The comments on a local session's issue posted after its latest plan revision, step report or review summary, other than those, that the step tools have not shown the session. `post_plan`, `finish_step` and `open_pull_request` add them to what they say, done or refused, so what a teammate writes on the issue reaches the agent at its next step boundary. A run gets comments as Multica delivers them. | |
| 플랜 리비전 | plan revision | `PlanRevision` | One version of the plan an issue's work follows: a comment the step tools post on the issue, carrying the relations it names and what changed from the version before. A newer one replaces it. | |
| 관계 | relation | `Relation`, `related=` | What a plan revision says of another issue: it depends on it (`depends_on`), which the step tools record as a blocker of this issue, it may conflict with it (`conflicts_with`), which they tell that issue in a comment, or its work may be the same as that issue's (`duplicates`), which they tell that issue too, leaving people to close this one as its duplicate. Each is recorded once, by the revision that first names it. | |
| 요구사항 | requirements | `Requirements` | What an issue's description says the work must do. A plan revision records the SHA-256 digest of the description it answers, and an approval lapses when the description no longer matches it. | |
| 요구사항 출처 | requirement sources | `Sources`, `[requirements]` | The files where a repository keeps what the work must do, beside the issue's description, as the command its contract declares prints them at the head of the base branch. A plan revision records the SHA-256 digest of what it printed; an approval lapses when the digest at a later step differs, and the contract says whether that step goes on and says so or is refused. | |
| 승인 | approval | `approval` | A member's move of an issue out of `backlog` into a status that is not finished, read from the timeline, made after the plan revision it approves, by a member who did not post that revision and is not the identity the step tools write as. It lapses when that plan revision's comment or the issue's description changes after it, or when the issue goes back to backlog. Nothing an agent writes with a run token counts as one. An agent a person runs under their own Multica sign-in, such as a local orchestrator, moves the issue as that person, and Multica records that move like one made on its screens. | |

## What the check reads

`cargo xtask check` parses each `.rs` file under `crates/` and `xtask/` with `syn` and splits every name
the code declares (items, fields, variants, bindings, and what an import renames to) into words on `_`
and case changes. A word in an `Avoid` cell fails the check. Paths, imports, method calls and field
accesses only refer to names declared elsewhere, so another crate's names are never refused; this
repository's are read where they are declared. Comments, string literals and macro bodies are not read.
A forbidden word inside a longer word (`xtask`) passes, and so does a synonym nobody listed.
