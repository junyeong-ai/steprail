# Codex 로컬 세션

상태: 구현, 2026-12-04. 15번 마일스톤이다. 착지한 뒤로 고치지 않는 기록이다. 지금 동작은 [architecture.md](../architecture.md)의 지도가
가리키는 코드가, 쓰는 법은 [guides/local-sessions.md](../guides/local-sessions.md)가 말한다. 근거는
[people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](../decisions/people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md)이고,
이 설계가 그 결정의 로컬 세션을 Codex로 넓힌다. 기대는 Codex의 동작은 premises.md의 [저장소의 하네스가 실리는 범위](../premises.md#저장소의-하네스가-실리는-범위)와 [MCP 서버와 안내](../premises.md#mcp-서버와-안내)에 있다.

로컬 세션은 지금 Claude Code뿐이다. Codex는 실행에서만 쓴다. 그래서 Codex를 주로 쓰는 사람은 같은 이슈를 자기 checkout에서 이어 갈 수
없다. 실행은 이미 두 에이전트 CLI가 한 이슈 브랜치를 이어 쓴다. 이 마일스톤으로 사람도 checkout의 루트에서 연 Codex 세션을 이슈에 잇는다.

## 장면

| 누가 | 하려는 것 | 받는 것 |
| --- | --- | --- |
| Codex를 쓰는 개발자 | 자기 checkout에서 이슈를 이어받아 일한다 | 저장소가 등록한 단계 도구. 처음 한 번 그 프로젝트를 신뢰하면 붙는다 |
| 두 CLI를 섞어 쓰는 팀 | 같은 이슈를 Claude Code와 Codex가 번갈아 잇는다 | 같은 이슈 브랜치, 같은 저장소 계약, 같은 단계 보고 |
| 이슈를 말하지 않고 일을 시작한 사람 | "이 버그 고쳐"로 시작한다 | 에이전트가 파일을 고치기 전에 이슈에 잇는다. Codex가 먼저 보이는 instructions의 첫 줄이 그 규칙을 담는다 |
| 프록시 뒤에서 일하거나 ssh로 push하는 사람 | 단계를 마친다 | 저장소가 적은 환경 변수가 단계 도구와 검사에 넘어가, 셸에서와 같이 push하고 검사한다 |
| Codex 실행을 맡긴 팀 | 저장소가 로컬 세션용 등록을 커밋한 뒤에도 실행을 돌린다 | 실행은 그 등록을 읽지 않고, 래퍼의 단계 도구만 쓴다 |

## 정한 것

- **로컬 세션은 checkout의 루트에서 연 Claude Code나 Codex의 세션이다.** 저장소의 하네스가 실린다는 결정의 근거는 Codex에도 맞는다.
  Codex는 루트에서 시작하면 저장소의 `AGENTS.md`를 싣는다(premises.md의 [저장소의 하네스가 실리는 범위](../premises.md#저장소의-하네스가-실리는-범위)).
- **저장소가 `.codex/config.toml`에 단계 도구를 등록한다.** `.mcp.json`과 같은 자리이고, 둘 다 커밋한다.

  ```toml
  [mcp_servers.steprail]
  command = "steprail"
  args = ["mcp"]
  tool_timeout_sec = 86400
  env_vars = ["SSH_AUTH_SOCK", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "https_proxy", "http_proxy", "no_proxy"]
  ```

  - Codex는 사람이 신뢰한 프로젝트에서만 이 파일을 읽는다. 신뢰하지 않은 프로젝트에서는 프로젝트 설정이 꺼져 있다고 경고하고 단계
    도구 없이 연다. 그래서 안내서는 처음 한 번 신뢰하라고 알린다.
  - 도구 호출 한도는 래퍼와 Claude Code의 등록과 같이 하루로 둔다. 한 번의 호출이 검사를 모두 돈다.
- **단계 도구가 받을 환경 변수는 저장소가 이름으로 적는다.** Codex는 stdio MCP 서버에 `PATH`, `HOME` 같은 16개만 넘기고, 그 밖의
  변수는 `env_vars`에 적힌 이름만 넘긴다. 단계 도구가 돌리는 git, `gh`, `multica`와 검사는 그 환경을 물려받는다. 적지 않은 변수는 셸에
  있어도 없는 것이 된다. 그러면 에이전트의 셸에서는 지난 시험이 `finish_step`의 검사에서는 실패하고, 프록시 뒤나 ssh 에이전트로 하는
  push가 실패한다.
  - 안내서는 프록시와 ssh 에이전트의 이름을 시작점으로 보이고, 검사가 읽는 도구의 변수(`JAVA_HOME` 같은 것)를 더하라고 한다.
  - 래퍼는 실행에서 자기 환경 변수의 이름을 모두 넘긴다. 로컬 세션에는 그 자리에 설 것이 없으므로 저장소가 적는다.
- **도구 호출의 승인은 저장소가 고른다.** Codex는 승인 모드를 두지 않은 MCP 서버의 도구를 부를 때마다 승인을 묻는다. 묻지 않게 하려면
  `default_tools_approval_mode = "approve"`를 더한다. 그 설정은 그 저장소의 모든 Codex 사용자에게 적용된다. 단계 도구는 그 사람의
  이름으로 push하고 이슈에 쓰므로, 안내서는 이 대가를 함께 적는다.
- **instructions의 첫 줄이 그것만으로 흐름의 첫 규칙을 담는다.** Codex는 단계 도구의 이름공간을 불러오기 전까지 instructions의 첫 줄만
  보인다. 그래서 첫 줄에 두 가지를 담는다. 파일을 고치기 전에 이슈에 잇는다는 것과, 직접 커밋하지 않고 `finish_step`으로 단계를 마친다는
  것이다. 다른 클라이언트가 instructions를 줄여 보일 때도 같은 줄이 남는다.
- **실행은 저장소의 `.codex/config.toml`을 읽지 않는다.** 래퍼는 단계 도구를 `-c`로 더하고, 설정 층은 합쳐지므로 같은 이름의 서버가
  읽히면 두 설정이 섞인다. 그러나 Codex의 신뢰는 그 경로 하나에만 적용되고, 상위 폴더에서 이어지지 않으며, `-c`로 바뀌지 않는다.
  실행의 checkout은 데몬 작업 폴더 아래에 실행마다 만들어지는 경로라 사람이 신뢰할 일이 없다. 그래서 래퍼의 검사는 지금처럼 Codex 자체
  설정(`CODEX_HOME`)만 본다.

## 버린 것

| 길 | 버린 이유 |
| --- | --- |
| 사용자 설정(`codex mcp add`)에 등록하기 | 그 사람의 모든 Codex 세션에 단계 도구가 붙는다. Multica와 무관한 저장소에서도 에이전트가 이슈에 이으려 할 수 있다 |
| 로컬에서도 `steprail-codex`로 Codex를 띄워 환경 변수를 모두 넘기기 | 실행 밖의 래퍼는 에이전트 CLI 그대로라는 약속이 깨진다. Codex를 띄우는 길이 둘이 되고, IDE나 데스크톱 앱의 Codex는 그 길을 지나지 않는다 |
| 단계 도구가 로그인 셸을 다시 띄워 환경을 되살리기 | 셸의 설정 파일에 기대는 추측이다. Claude Code의 세션과 검사 환경이 달라진다 |
| 래퍼가 저장소의 `.codex/config.toml`에 `steprail` 서버가 있으면 실행을 거절하기 | Codex 로컬 세션을 들인 모든 저장소에서 Codex 실행이 막힌다. 실행에서는 그 파일이 읽히지 않는다 |
| 첫 줄 대신 저장소의 `AGENTS.md`에 흐름을 적게 하기 | 저장소마다 사본이 생기고, 단계 도구의 버전과 어긋난다 |

## 결정과 계약에서 바뀌는 것

- 로컬 세션의 결정 기록이 바뀐다. 사람이 일하는 자리가 Claude Code나 Codex의 세션이 된다.
- 용어집의 로컬 세션 행, `AGENTS.md`의 첫 문단, 안내서 local-sessions.md가 바뀐다.
- 단계 도구의 instructions 첫 줄이 바뀐다. 공개 계약은 바뀌지 않는다.

## 판정 지표

- Codex 로컬 세션에서 만든 단계 커밋의 수와, 같은 이슈를 두 CLI가 이어 쓴 이슈의 수.
- Codex 로컬 세션의 `finish_step`이 검사나 push에서 실패한 뒤, 같은 명령이 사람의 셸에서는 지난 횟수. 적은 환경 변수가 모자란 신호다.

## 확인한 것

팀이 운영하는 dev 배포의 시험 이슈에서, 신뢰한 시험 저장소의 Codex 로컬 세션이 이슈를 읽고 플랜 리비전을 올린 뒤 단계를 마쳐 커밋하고
push하고 단계 보고를 남겼다. 이슈를 말하지 않고 시작한 세션이 파일을 고치기 전에 단계 도구를 부른 것과, `env_vars`에 그 환경에 없는
이름이 있어도 단계 도구가 뜬 것도 한 번씩 보았다(premises.md의 [로컬 세션](../premises.md#로컬-세션)). 대화형 세션이 도구 호출의 승인을 묻는 화면은
사람이 Codex를 열어야 보이므로 확인하지 않았다.
