# Claude 래퍼

상태: 구현, 2026-11-29. 2번 마일스톤이다. 착지한 뒤로 고치지 않는 기록이다. 지금 동작은 [architecture.md](../architecture.md)의 지도가 가리키는 코드가, 설치와 등록은
[guides/multica-runs.md](../guides/multica-runs.md)가 말한다. 근거는
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](../decisions/steprail-runs-on-multica-through-the-surfaces-it-promises.md),
[agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md](../decisions/agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md),
[agents-write-outside-the-workdir-where-steprail-toml-declares-or-their-reviewer-allows-and-cannot-read-infrastructure-identities-or-the-multica-sign-in.md](../decisions/agents-write-outside-the-workdir-where-steprail-toml-declares-or-their-reviewer-allows-and-cannot-read-infrastructure-identities-or-the-multica-sign-in.md),
[people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](../decisions/people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md)다.

래퍼는 사람 없이 맡긴 Multica 실행을 위한 길이다. 이 마일스톤으로, 커스텀 런타임 프로필 `steprail-claude`에 묶인 에이전트에게 맡긴
이슈가 샌드박스 안의 Claude Code로 돈다. 저장소의 하네스는 로컬 세션과 똑같이 적용된다. 단계 도구는 3번 마일스톤이 만든 `steprail mcp`다.

## 데몬이 래퍼를 부르는 모양

Multica 저장소의 커밋 `ad746a6`에서 읽었다.

- 인자는 `<래퍼> <fixed_args> <프로토콜 인자> <사용자 인자>` 순서로 온다. 프로토콜 인자는 `-p --output-format stream-json
  --input-format stream-json --verbose --include-partial-messages --permission-mode bypassPermissions --disallowedTools AskUserQuestion`이고,
  경우에 따라 `--model`, `--effort`, `--max-turns`, `--resume`이 붙는다(`buildClaudeArgs`).
- 에이전트에 관리되는 MCP 설정이 있으면 `--strict-mcp-config`와 `--mcp-config <임시 파일>`이 붙는다. 없으면 둘 다 없고, Claude는 소유자의
  로컬 MCP 서버를 물려받는다.
- 비활성 스킬 정책이 있으면 마지막에 `--settings <파일>`이 붙는다. 그 파일에는 `skillOverrides`와 `permissions.deny`의 `Skill(...)` 규칙이
  든다(`prepareClaudeSkillSettings`).
- 프롬프트는 stdin의 stream-json으로 들어오고, 데몬은 stdout의 stream-json을 읽는다.

## 장면

| 장면 | 래퍼가 하는 일 |
| --- | --- |
| 데몬의 버전 확인이나 모델 확인(`MULTICA_TASK_ID`가 없다) | 받은 인자 그대로 `claude`를 `exec`한다 |
| 저장소가 하나인 프로젝트의 이슈 | checkout, 기준 커밋의 계약, 준비 명령, 샌드박스, checkout의 루트에서 `exec` |
| 같은 이슈의 다음 실행 | 같은 checkout 폴더에서, Multica가 기본 브랜치에서 새로 만든 실행의 브랜치로 시작한다. 계약은 기준 커밋에서 다시 읽고, 준비 명령을 다시 돌린다 |
| 채팅 실행, 또는 저장소가 없는 프로젝트의 이슈 | checkout 없이, 선언 없는 계약으로 샌드박스 안에서 돈다 |
| 저장소가 둘 이상인 프로젝트 | 거절한다. 어느 저장소의 계약을 따를지 정할 수 없다 |
| `local_directory` 자원이 있는 프로젝트 | 거절한다. 사람의 작업 폴더에서 그 자리로 도는 실행은 v0에서 다루지 않는다 |
| 기준 커밋에 `steprail.toml`이 없다 | 선언 없는 계약으로 돌고, 그 사실을 stderr에 남긴다 |
| `steprail.toml`이 잘못됐거나 더 새 버전이다 | 거절한다. 쓰기 경로나 준비 명령을 조용히 빼면 실행의 결과가 달라진다 |
| 준비 명령이 실패하거나 시간을 넘긴다 | 거절한다. 어느 명령이 어떻게 끝났는지 남긴다 |
| 샌드박스를 띄울 수 없는 기계 | `failIfUnavailable`에 따라 Claude가 시작을 거절한다 |
| 쓰기 경로가 가려 둔 신원을 품는다(`~/.config`와 `~/.config/gcloud`) | 가려 둔 경로는 늘 `denyWrite`에 있으므로 그 안은 쓰지 못한다 |
| 인자가 래퍼가 받는 목록에 없다(`--add-dir`, `--setting-sources`, `--plugin-dir`, `--debug-file` 등) | 거절한다. 조용히 빼면 에이전트를 설정한 사람이 뜻한 것과 다르게 돈다 |
| `--settings`가 데몬의 스킬 정책 밖의 설정을 담는다(`sandbox`, `hooks`, `permissions.additionalDirectories` 등) | 거절한다 |
| 에이전트의 MCP 설정에 `steprail`이라는 서버가 있다 | 거절한다. 단계 도구의 이름이다 |

거절은 이슈에 댓글로 이유를 남기고 0이 아닌 상태로 끝낸다. 댓글로 시작된 실행은 그 댓글의 스레드 아래에 답한다. Multica가 위에 놓인
댓글을 거부하기 때문이다. 이슈에 남기는 글은 사람이 읽는 제품 문구이므로 한국어 합니다체로 쓴다.

## 순서

1. `MULTICA_TASK_ID`가 없으면 `claude`를 그대로 `exec`한다. 있으면 integration contract인 다섯 변수를 읽는다. 하나라도 없으면 stderr에
   남기고 끝낸다. 토큰이 없으면 이슈에 쓸 수도 없다.
2. `multica agent tasks <MULTICA_AGENT_ID> --output json`에서 이 실행을 찾아 이슈와 프로젝트를 안다. `multica project resource list`로
   프로젝트의 `github_repo` 자원을 읽는다.
3. 저장소가 하나면 작업 폴더에서 `multica repo checkout <url>`을 돌리고, stdout으로 받은 경로를 checkout으로 삼는다.
4. 기준 커밋을 정한다. 실행 브랜치와, checkout이 갈라져 나온 기본 브랜치의 merge-base다. 기본 브랜치를 읽을 수 없으면 거절한다. 계약을
   어디서 읽을지 모르기 때문이다.
5. `git show <기준 커밋>:steprail.toml`을 읽는다.
6. 준비 명령을 checkout의 루트에서 `sh -c`로, 샌드박스 밖에서 차례로 돌린다. 시간을 넘기면 프로세스 묶음째 끝낸다. 출력은 작업 폴더의
   `steprail-setup.log`에 남기고, stderr에는 명령 줄만 쓴다. 데몬은 실패한 실행의 stderr 끝 2048바이트를 이슈에 올리는데(`withAgentStderr`),
   준비 명령의 출력은 검사의 출력처럼 비밀을 담을 수 있다.
7. 인자를 다시 짜서 `claude`를 checkout의 루트에서 `exec`한다. 저장소가 없으면 Multica처럼 작업 폴더에서 띄운다.

## 정한 것

- **래퍼는 자기 stdout에 쓰지 않는다.** stdout은 데몬과 Claude 사이의 stream-json이다. 래퍼의 말은 stderr로 간다.
- **에이전트는 checkout의 루트에서 시작한다.** Multica처럼 작업 폴더에서 시작하면 저장소의 스킬과 훅이 실리지 않고, 지침과 규칙은
  저장소 파일을 연 뒤에야 붙는다(premises.md의 [저장소의 하네스가 실리는 범위](../premises.md#저장소의-하네스가-실리는-범위)). 루트에서 시작하면 상위 폴더인 작업 폴더의 Multica 브리프는 조상
  `CLAUDE.md`로 실린다. Multica가 작업 폴더에 둔 스킬은 `--add-dir=<작업 폴더>`로 싣는다. `--add-dir`은 여러 값을 받으므로 `=`로 붙여
  넘긴다. 작업 폴더는 원래 에이전트가 쓰는 곳이라 쓰기 범위는 넓어지지 않는다.
- **checkout의 git 디렉터리는 실제 경로로 막는다.** `multica repo checkout`이 만드는 worktree의 `.git`은 파일이고, git 디렉터리는 작업 폴더
  밖 데몬의 캐시에 있다. 래퍼는 `git rev-parse --git-dir --git-common-dir`로 두 디렉터리를 읽어 `denyWrite`와 `Edit` 거부에 넣는다.
  `**/.git`만 막았던 실행에서는 에이전트가 worktree의 git 디렉터리에 쓸 수 있었다.
- **macOS의 사용자 임시 폴더는 열지 않는다.** macOS의 `mktemp`는 경로가 없으면 `TMPDIR`이 아니라 이 폴더(`/var/folders/…/T/`)에
  만들므로, 샌드박스 안에서는 실패한다. 그러나 이 폴더에는 데몬 소유자의 다른 앱이 쓰는 임시 파일, 잠금 파일, 소켓이 함께 있다. 열면
  에이전트가 샌드박스 밖에서 도는 프로그램의 파일을 고칠 수 있다. 그래서 열지 않고, 스크립트가 `TMPDIR`을 경로로 주도록
  [multica-runs.md](../guides/multica-runs.md)에서 안내한다.
- **checkout 루트의 `.claude/settings.json`과 `.claude/settings.local.json`에는 쓰지 못하게 한다.** 루트에서 시작하면 이 파일의 훅이
  샌드박스 밖에서 돈다. 사람 없이 도는 실행이 자기 다음 세션의 훅을 고치지 못하게 하려는 것이다. 저장소의 Claude 설정을 바꾸는 일은
  로컬 세션에서 한다.
- **진짜 `claude`는 데몬의 PATH에서 찾는다.** 래퍼의 이름이 `steprail-claude`라서 자기 자신과 겹치지 않는다.
- **설정은 인라인 JSON으로 넘긴다.** Claude Code는 `--settings`에 파일 대신 JSON 문자열을 받는다(2.1.332의 도움말). 파일로 두면 샌드박스가
  쓸 수 있는 임시 폴더에 두거나 실행이 끝난 뒤에 지워야 한다. 인라인이면 에이전트가 고칠 파일이 없고 남는 파일도 없다.
- **데몬의 `--settings`는 Steprail의 설정과 하나로 합친다.** 객체는 재귀로 합치고, 배열은 합집합으로, 스칼라는 Steprail의 값으로 둔다. 그래서
  데몬의 스킬 거부 규칙과 Steprail의 샌드박스가 함께 적용된다. Claude가 `--settings`를 여러 번 받을 때 합치는지는 확인하지 않았으므로 그에
  기대지 않는다.
- **래퍼는 아는 인자만 넘긴다.** 데몬의 프로토콜 인자와 에이전트에 흔히 주는 인자(`--model`, `--effort`, `--max-turns`, `--resume`,
  `--allowedTools`, `--append-system-prompt` 등)만 받고, 나머지는 거절한다. Claude Code의 프로세스 자신은 샌드박스 밖에서 돌기 때문이다.
  `--debug-file`처럼 그 프로세스가 파일을 쓰는 인자도 있고, `--append-system-prompt-file`처럼 가려 둔 파일을 읽어 모델에게 넘기는 인자도 있다.
  넓히는 인자를 하나씩 막는 목록은 Claude Code가 플래그를 더할 때마다 뒤처진다.
- **받은 `--settings`에는 데몬의 스킬 정책만 둔다.** `skillOverrides`와 `permissions.deny`만 받고 합친다. 그 밖의 키는 Steprail의 샌드박스를
  넓히거나, 훅처럼 샌드박스 밖에서 돈다.
- **`--mcp-config`는 한 값으로 넘긴다.** 데몬이 준 파일을 읽어 그 서버들에 단계 도구를 더한다. Claude가 `--mcp-config`를 여러 번 받을 때
  합치는지는 확인하지 않았다. 단계 도구는 래퍼 옆에 함께 설치한 `steprail`이고, 저장소가 없는 실행에는 붙이지 않는다. 섬길 checkout이
  없기 때문이다.
- **늘 `--strict-mcp-config`를 붙인다.** 소유자의 로컬 MCP 서버는 샌드박스 밖에서 소유자의 신원으로 돈다. 에이전트가 그 신원으로 다른
  시스템에 작용하지 못하게 한다는 결정을 따른 것이다. 에이전트에게 필요한 MCP 서버는 Multica의 에이전트 MCP 설정에 둔다. 데몬의
  `--mcp-config`는 위와 같이 단계 도구와 합쳐 넘긴다.
- **`--setting-sources project --permission-prompts none`을 붙인다.** 소유자의 사용자 설정(허용 목록, 훅)이 실행에 섞이지 않는다.
- **샌드박스 설정**은 실행으로 확인한 키를 쓴다(premises.md의 [Claude Code의 샌드박스](../premises.md#claude-code의-샌드박스)).
  - `sandbox`: `enabled`, `failIfUnavailable`, `allowUnsandboxedCommands: false`, `filesystem.allowWrite`(쓰기 경로),
    `filesystem.denyWrite`(`**/.git`, 가려 둔 경로, checkout 루트의 Claude 설정 파일), `network.allowLocalBinding`,
    `enableWeakerNetworkIsolation`, `credentials.files`와 `credentials.envVars`의 거부.
  - `permissions`: `blockWritesOutsideWorkingDirectories`, 거부 규칙 `Edit(**/.git/**)`, Claude 설정 파일의 `Edit(...)`, 가려 둔 경로의
    `Read(...)`.
  - `network.allowLocalBinding`이 있어야 샌드박스 안의 `multica repo checkout`처럼 데몬의 localhost 포트를 쓰는 명령이 돈다.
  - `enableWeakerNetworkIsolation`이 있어야 macOS의 샌드박스 안에서 에이전트의 `multica` CLI 같은 Go 프로그램이 HTTPS 서버의 인증서를
    검증한다. 이 키는 시스템의 인증서 신뢰 서비스(`com.apple.trustd.agent`)를 연다. Claude Code는 그 서비스로 데이터가 나갈 수 있다고
    경고한다. 그러나 샌드박스의 네트워크는 이미 열려 있으므로, 그 서비스로 새로 닿는 곳은 없다.
- **가려 둔 신원**은 셸, 클라우드, 클러스터, 컨테이너 레지스트리, 비밀 저장소, 두 에이전트 CLI의 로그인과 키, 그리고 `~/.multica`다.
  목록은 `crates/steprail-cli/src/hidden.rs`에 있다.
- **기준 커밋은 단계 도구와 같은 방법으로 정한다.** HEAD와 `origin/HEAD`의 merge-base다. 프로젝트가 ref를 고정했어도 그렇다. 래퍼와 단계
  도구가 같은 커밋에서 같은 계약을 읽어야 하기 때문이다.

## 확인한 것

실제 Multica에서 확인한 것과 확인하지 않은 것은 premises.md의 [맡긴 실행](../premises.md#맡긴-실행)에 있다. 확인하면서 고친 것이 둘 있다. git
디렉터리를 실제 경로로 막는 것, 그리고 준비 명령의 출력을 작업 폴더의 파일에 남기는 것이다.

## 계약에서 바뀌는 것

없다. 래퍼가 읽는 `[[setup]]`과 `[[writable]]`은 v0에 이미 있다.
