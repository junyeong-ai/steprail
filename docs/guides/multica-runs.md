# Multica 실행에 래퍼 쓰기

사람 없이 Multica 에이전트에게 맡긴 이슈를, 샌드박스 안의 Claude Code나 Codex로 돌리는 방법이다. 래퍼 `steprail-claude`와
`steprail-codex`는 실행의 저장소를 checkout하고, 저장소 계약의 준비 명령을 돌린다. 그런 다음 checkout의 루트에서 샌드박스를 건 에이전트 CLI를
띄운다. 저장소의 하네스는 로컬 세션과
똑같이 실리고, 에이전트는 단계 도구로 단계를 커밋한다.

## 준비

- Multica 데몬이 도는 기계. 그 기계의 `multica` CLI와, 쓸 에이전트 CLI(`claude`나 `codex`)가 로그인되어 있어야 한다. Codex는
  0.172.0부터 받는다.
- 이 저장소의 checkout과, 그 `rust-toolchain.toml`이 정한 Rust 툴체인.
- 실제로 확인한 것은 macOS다([premises.md](../premises.md)의 5절과 7절). Linux에서의 샌드박스는 확인하지 않았다.

## 설치

이 저장소의 checkout에서 설치한다. `steprail`, `steprail-claude`, `steprail-codex`, `steprail-smoke`가 함께 `~/.cargo/bin`에 놓인다. 래퍼는 단계 도구를 자기 옆의 `steprail`에서
찾으므로, 둘은 같은 폴더에 있어야 한다. 그 폴더는 데몬의 `PATH`에 있어야 한다.

```bash
cargo install --path crates/steprail-cli --locked
```

## 런타임과 에이전트 등록하기

래퍼를 그 에이전트 CLI 계열의 커스텀 런타임 프로필로 등록한다. 데몬이 명령을 찾으면 런타임 목록에 online으로 올라온다.

```bash
multica runtime profile create --protocol-family claude --command-name steprail-claude --display-name steprail-claude
multica runtime profile create --protocol-family codex --command-name steprail-codex --display-name steprail-codex
multica runtime list
```

그 런타임으로 에이전트를 만든다. 이 에이전트에게 맡긴 이슈가 래퍼로 돈다. 같은 데몬의 기본 Claude 런타임에 묶인 에이전트는 샌드박스 없이
데몬 사용자의 권한으로 돈다.

```bash
multica agent create --name <소유자>-claude --runtime-id <런타임 id> --model <모델>
```

에이전트는 저장소가 아니라 워크스페이스에 속하므로 저장소마다 만들지 않는다. 어느 프로젝트의 이슈든 그 에이전트에게 맡길 수 있다.
에이전트의 이름은 실행이 쓴 댓글의 머리와 받은편지함에 작성자로 보이고, 한 워크스페이스에 하나뿐이어야 한다. 그래서 런타임 프로필의
이름(`steprail-claude`)을 그대로 쓰지 않고, 데몬 소유자와 에이전트 CLI로 짓는다(`<소유자>-claude`, `<소유자>-codex`). 런타임 프로필의
이름은 누구의 에이전트인지 말하지 못하고, 한 사람이 쓰면 다른 사람은 쓸 수 없다. 런타임(데몬의 기기), 모델, 소유자는 Multica가 작성자의
아바타에 마우스를 올린 카드에 보인다.

## 프로젝트와 저장소

래퍼는 이슈의 프로젝트가 저장소(`github_repo`)를 하나만 둘 때 그 저장소를 checkout한다. 그리고 이슈가 기록한 브랜치로 옮긴다. 기록한
브랜치가 없으면 `steprail/<이슈 키>`로 옮겨 이슈에 기록한다. 앞 실행이나 사람의 로컬 세션이 push한 단계가 있으면 그것을 잇는다. 이을 단계가 없으면 데몬이
checkout한 자리, 곧 프로젝트가 고정한 ref나 원격의 기본 브랜치에서 브랜치를 새로 만든다. 기준 브랜치는 고정한 ref가 원격의 브랜치일 때
그 브랜치이고, 아니면 원격의 기본 브랜치다. 고정한 태그나 커밋은 시작점일 뿐이다. 저장소가 없거나 채팅 실행이면 checkout 없이 작업
폴더에서 돈다. 다음 경우에는 실행을 시작하지 않고, 이슈에 이유를 남긴다.

- 저장소가 둘 이상이다. 어느 저장소의 계약을 따를지 정할 수 없다.
- 로컬 폴더 자원(`local_directory`)이 있다.
- 이슈의 브랜치가 데몬 기계의 checkout과 원격에서 서로 갈라져 있다.
- 기준 브랜치를 정할 수 없거나, 기준 커밋의 `steprail.toml`이 잘못됐다.
- 준비 명령이 실패하거나 제한 시간을 넘긴다. 그 출력은 이슈에 올리지 않고, 데몬 기계의 작업 폴더에 `steprail-setup.log`로 남긴다.
- 런타임 프로필이나 에이전트 설정에 래퍼가 받지 않는 인자가 있다.

## 저장소 계약

`steprail.toml`은 기준 커밋에서 읽는다. 실행이 고친 계약은 그 실행에 아무것도 넓히지 않는다. 검사와 사진 명령을 선언하는 법은
[local-sessions.md](local-sessions.md)에 있다. 실행에는 다음 둘을 더할 수 있다.

```toml
version = 0

# checkout의 루트에서 샌드박스 밖에서, 에이전트가 시작하기 전에 차례로 돈다.
[[setup]]
run = "npm ci"
timeout = "15m"

# 에이전트의 명령이 작업 폴더와 임시 폴더 밖에서 쓸 수 있는 경로. 도구의 캐시 같은 곳이다.
[[writable]]
path = "~/.npm"
```

## 승인을 기다리는 실행

저장소가 승인을 선언했으면([local-sessions.md](local-sessions.md)), 맡긴 일은 플랜의 승인을 거쳐 이어진다.

- 에이전트는 플랜을 이슈에 올리고 실행을 끝낸다. 단계 도구가 이슈를 backlog로 옮기므로, 보드에서 승인을 기다리는 이슈가 보인다.
- member가 플랜을 읽고 이슈를 backlog에서 끝나지 않은 status로 옮기면 승인된다. 옮긴 사람이 맡은 에이전트를 호출할 수 있으면 같은
  이동으로 다음 실행이 시작되고, 그 실행은 이슈의 브랜치에서 승인된 플랜으로 일을 잇는다. 이슈에 끝나지 않은 차단 이슈가 있으면, 실행은
  차단 이슈가 모두 끝날 때 시작된다.
- Multica v0.14.0부터 private 에이전트는 그 owner만 호출할 수 있다. `public_to` 에이전트는 열어 둔 사람이나 워크스페이스만 호출할 수
  있다. 호출할 수 없는 member가 옮겨도 승인은 되지만 실행은 시작되지 않고, Multica가 이슈에 그렇게 알린다. 그때는 호출할 수 있는 사람이
  댓글로 에이전트를 멘션해 실행을 시작한다. 차단 이슈가 끝날 때의 자동 시작도 일어나지 않는다.
- 실행에서는 데몬 소유자도 승인할 수 있다. 실행은 에이전트로 쓰고, 소유자의 Multica 로그인은 샌드박스가 가리기 때문이다. 다만 로컬
  세션에서 그 플랜 리비전을 올린 사람은, 실행이 일을 이어받아도 그 리비전을 승인할 수 없다.
- 일하다 플랜이 바뀌면 에이전트는 새 리비전을 올리고 실행을 다시 끝낸다. 이슈는 다시 승인을 기다린다.

## 리뷰에 넘기는 실행

저장소가 `[pull_request]`를 선언했으면([local-sessions.md](local-sessions.md)), 에이전트는 플랜의 마지막 단계를 마친 뒤
`open_pull_request`로 풀 리퀘스트를 열고 실행을 끝낸다.

- 명령은 샌드박스 밖에서 돌고, forge의 로그인은 데몬 소유자의 것을 쓴다.
- 이슈의 status는 Multica가 실행에 주는 안내대로 에이전트가 옮긴다. 기본은 리뷰를 기다리는 `in_review`다.
- 리뷰 댓글로 다음 실행이 시작되면, 그 실행은 같은 이슈 브랜치에서 단계를 더하고 다시 `open_pull_request`를 부른다. 명령은 열린 풀
  리퀘스트를 고친다.

## 도는 실행의 방향 바꾸기

에이전트가 도는 동안 이슈에 단 댓글은 Multica가 그 실행에 전한다. 웹의 댓글 입력창에서 받는 에이전트마다 하나를 고른다.

| 고르는 것 | 일어나는 일 |
| --- | --- |
| 도는 턴에 넣기(기본) | 에이전트가 다음에 도구를 쓸 때 그 댓글을 받는다. 턴이 먼저 끝나면 그 댓글이 다음 실행을 시작한다 |
| 턴이 끝난 뒤에 | 지금 턴이 끝나면 그 댓글로 새 실행이 시작된다 |
| 다시 시작 | 지금 턴을 멈추고 그 댓글로 새 실행을 시작한다 |
| 부르지 않기 | 댓글만 남는다 |

- 그 에이전트를 부를 수 있는 사람만 도는 턴에 넣을 수 있다. 파일이 붙은 댓글은 턴에 넣지 못한다.
- CLI에서는 `multica issue comment add <이슈> --content "..." --steer-active`가 도는 턴에 넣고, `multica issue cancel-task`가 실행을 멈춘다.
- 단계 도구는 실행에 이슈의 댓글을 따로 전하지 않는다. 누가 실행을 움직일 수 있는지는 Multica의 에이전트 권한이 정한다.
- 실행이 `ask_issue`로 다른 이슈에 물으면, 그 실행의 단계 경계가 문의 스레드에 달린 답글을 더해 보인다. 다른 이슈의 스레드는 Multica가
  실행에 전하지 않기 때문이다. 실행이 단 문의는 그 이슈를 맡은 에이전트를 깨우지 않는다.

## 다른 이슈에 기대는 실행

에이전트는 실행에서도 플랜을 쓰기 전에 진행 중인 작업을 읽고, 기대는 이슈, 충돌할 수 있는 이슈, 같은 일일 수 있는 이슈를 플랜에 적는다
([local-sessions.md](local-sessions.md)).

- 기대는 이슈는 이 이슈의 차단 이슈로 걸린다. 차단 관계는 이미 도는 실행을 멈추지 않으므로, 그 이슈가 끝나기 전에 할 수 있는 일이 없으면
  에이전트가 실행을 끝낸다.
- 같은 일일 수 있는 이슈를 적어도 실행은 이어진다. 사람이 중복인지 정하기 전에 단계가 커밋되지 않게 하려면 저장소가 플랜의 승인을
  선언한다. 그러면 그 리비전도 승인을 기다린다.
- 차단 이슈가 모두 끝나면 Multica가 이슈의 담당을 깨운다. 이슈를 backlog에서 꺼낸 사람이 그 에이전트를 호출할 수 없었으면 깨우지 않는다. 담당이 에이전트면 다음 실행이 이슈의 브랜치에서 일을 잇는다. 이슈가 backlog에
  있으면 깨우지 않으므로, 승인을 기다리는 이슈는 승인된 뒤에 이어진다.

## 실행의 한도

Steprail은 예산을 두지 않는다([결정 기록](../decisions/steprail-builds-no-budget-and-run-limits-stay-with-the-agent-cli-as-the-multica-agent-sets-them.md)).

- Claude 실행의 비용 한도는 에이전트의 인자로 건다. 래퍼가 그 인자를 Claude Code에 넘긴다.

  ```bash
  multica agent update <에이전트> --custom-args '["--max-budget-usd", "5"]'
  ```

- Codex 실행에는 지금 걸 수 있는 비용 한도가 없다.
- 이슈에서 쓴 토큰은 `multica issue usage <이슈>`로 본다.

## 샌드박스가 막는 것

- 에이전트의 셸 명령은 작업 폴더, 임시 폴더, 쓰기 경로에만 쓴다. git 디렉터리와 checkout의 `.claude/settings.json`,
  `.claude/settings.local.json`, `.codex/`에는 쓰지 못한다. 그래서 커밋과 push는 단계 도구만 한다. 이슈 브랜치는 두 런타임의 실행이 이어
  쓰므로, 두 래퍼 모두 두 에이전트 CLI의 설정 파일을 지킨다.
- Claude Code 실행의 명령은 작업 폴더에도 임시 폴더에도 `.git` 디렉터리를 만들지 못하므로, `git init`과 `git clone`이 실패한다. 작업
  트리가 있어야 하는 준비는 저장소 계약의 준비 명령으로 둔다. 준비 명령은 에이전트 CLI가 시작되기 전에 샌드박스 밖에서 돈다. 작업 트리
  없이 커밋만 읽는 스크립트는 임시 폴더에 `.git`이 아닌 이름의 bare 저장소를 만들어 쓸 수 있다.
- macOS의 `mktemp`는 경로를 주지 않으면 `TMPDIR`이 아니라 시스템의 사용자 임시 폴더에 만든다. Claude Code의 샌드박스는 그 폴더에 쓰지
  못하게 하므로, 실행에서 도는 스크립트는 `mktemp -d "${TMPDIR:-/tmp}/<이름>.XXXXXX"`처럼 경로를 준다.
- 셸, 클라우드, 클러스터, 컨테이너 레지스트리, 비밀 저장소의 신원과, 에이전트 CLI의 로그인, 데몬 소유자의 Multica 로그인(`~/.multica`)은
  읽지 못한다. 목록은 `crates/steprail-cli/src/hidden.rs`에 있다. forge와 패키지 레지스트리의 자격, 실행 토큰, OS 키체인은 가리지 않는다.
- 네트워크는 열려 있다. 검사와 준비 명령은 샌드박스 밖에서 에이전트가 쓴 코드를 돌린다. 그러므로 누가 어느 에이전트에게 이슈를 맡길 수
  있는지는 Multica의 에이전트 권한으로 정한다.

## 래퍼가 넘기는 인자

래퍼는 아는 인자만 에이전트 CLI에 넘긴다. 그 밖의 인자를 받으면 실행을 시작하지 않고 이슈에 이유를 남긴다.

`steprail-claude`는 데몬의 프로토콜 인자와 `--model`, `--fallback-model`, `--effort`, `--max-turns`, `--max-budget-usd`,
`--resume`, `--allowedTools`, `--disallowedTools`, `--append-system-prompt`가 그것이다. 에이전트의 MCP 설정은 단계 도구와 합쳐 넘긴다.
`--settings`는 데몬이 비활성 스킬을 막는 설정만 받는다.

`steprail-codex`는 `app-server --listen stdio://`와 모델에 관한 `-c`(`model`, `model_reasoning_effort`, `model_reasoning_summary`,
`model_verbosity`, `service_tier`, `features.fast_mode`), 그리고 `--enable fast_mode`와 `--disable fast_mode`를 넘긴다. 샌드박스와 단계
도구의 설정은 그 뒤에 `-c`로 더하므로, 데몬이 실행마다 쓰는 `config.toml`보다 앞선다. Codex 쪽 설정에 이름이 `steprail`인 MCP 서버가
이미 있으면 실행을 시작하지 않는다.

`steprail-codex`는 Codex를 띄운 뒤 데몬과 Codex 사이에 남는다. 데몬이 작업 폴더에서 여는 스레드를 checkout의 루트에서 열게 하기 위해서다.
작업 폴더에는 `steprail-codex-root` 파일을 둔다. 그 파일이 있어야 Codex가 작업 폴더의 Multica 안내와 저장소의 `AGENTS.md`를 함께
읽는다.
