# Codex 래퍼

상태: 설계, 2026-11-29. 구현 계획의 7번 마일스톤이다. 기대는 Codex와 Multica의 동작은 [premises.md](../premises.md)의 5절에 있다.

이 마일스톤이 끝나면, Codex를 쓰는 Multica 에이전트에게 맡긴 이슈도 Claude 래퍼의 실행과 같은 약속으로 돈다.

- 저장소를 checkout하고 준비 명령을 돌린다.
- Codex는 checkout의 루트에서 저장소의 하네스와 Multica의 안내를 함께 싣는다.
- 샌드박스는 작업 폴더, 임시 폴더, 쓰기 경로에만 쓰고, 가려 둔 신원을 읽지 못한다.
- 커밋은 단계 도구만 한다.

## 장면

| 장면 | 래퍼가 하는 일 |
| --- | --- |
| 런타임 프로필을 등록할 때의 `--version`, 모델 목록을 읽는 `debug models` | 실행 밖이므로 `codex`를 그대로 띄운다 |
| 실행 중 턴이 시간을 넘겨 데몬이 `--version`을 다시 돌린다 | `app-server`가 아닌 호출이므로 `codex`를 그대로 띄운다 |
| 저장소가 하나인 프로젝트의 실행 | 저장소를 준비하고, 설정을 얹은 `codex app-server`를 자식으로 띄운 뒤 데몬의 요청을 중계한다 |
| 저장소가 없는 실행 | 작업 폴더에서 같은 샌드박스로 띄운다. 바꿀 `cwd`가 없으므로 중계하지 않는다 |
| 받지 않는 인자, 맞지 않는 Codex 버전, `steprail`이라는 MCP 서버가 이미 있다 | 띄우지 않고 이슈에 이유를 남긴다 |

## 정한 것

- **`exec`하지 않고 중계한다.**
  - 데몬은 `thread/start`와 `thread/resume`의 `cwd`로 작업 폴더를 보낸다. 그대로 두면 Codex는 checkout의 위에서 스레드를 열고, 저장소의
    `AGENTS.md`와 하네스를 싣지 않는다.
  - 래퍼는 Codex를 자식으로 띄운다. 데몬의 요청을 한 줄씩 넘기면서, `params.cwd`가 작업 폴더인 요청만 checkout의 루트로 바꾼다. 메서드 이름으로
    고르지 않으므로, Codex가 스레드를 여는 메서드를 더해도 같은 규칙이 적용된다. 응답과 알림은 그대로 데몬에게 간다.
  - 래퍼는 자식이 끝나면 그 종료 코드로 끝난다. 데몬은 실행을 끝낼 때 프로세스 묶음을 통째로 끝내므로, 래퍼와 Codex가 함께 끝난다.
- **Multica의 안내도 함께 싣는다.**
  - 데몬은 실행의 안내를 작업 폴더의 `AGENTS.md`에 쓴다. Codex는 프로젝트 루트부터 `cwd`까지의 `AGENTS.md`를 읽는다.
  - 그래서 래퍼는 작업 폴더에 표지 파일 `steprail-codex-root`를 두고 `project_root_markers`를 그 이름 하나로 준다. 그러면 작업 폴더의 안내와
    저장소의 `AGENTS.md`가 함께 실린다.
  - 래퍼는 그 안내 파일을 읽지 않는다. Codex가 읽는 범위만 정한다.
- **설정은 모두 `-c`로, 받은 인자 뒤에 준다.** `-c`는 뒤의 것이 이기고, 데몬이 쓴 `config.toml`보다 앞선다.
  - `approval_policy = "never"`: 데몬은 권한 상승 요청을 모두 받아들인다. 그러니 이 값이 아니면 에이전트가 청해서 샌드박스를 넓힐 수 있다.
  - `sandbox_mode = "workspace-write"`와 권한 프로필 `steprail`(`extends = ":workspace"`, 네트워크 켬). 파일 시스템 규칙은 다음과 같다.
    - 쓰기: 작업 폴더와 쓰기 경로.
    - 읽기만: checkout의 `.git`과 git 디렉터리.
    - 읽기만: `.claude/settings.json`, `.claude/settings.local.json`, `.codex/`.
    - 읽지 못함: 가려 둔 신원(`src/hidden.rs`).
  - `shell_environment_policy.exclude`: 가려 둔 신원의 환경 변수.
  - `mcp_servers.steprail`: 단계 도구.
    - 도구 승인은 `approve`로 둔다. 답할 사람이 없기 때문이다.
    - `env_vars`에는 래퍼가 받은 환경 변수의 이름을 모두 적는다. Codex는 MCP 서버에 기본 변수 몇 개만 넘기는데, 단계 도구는 실행 문맥의
      `MULTICA_*`와 forge 자격을 그대로 써야 한다. 값은 인자에 싣지 않는다.
- **에이전트 CLI의 설정 파일은 두 래퍼가 함께 지킨다.**
  - 이슈 브랜치는 런타임끼리 이어진다. 그래서 Codex 실행이 커밋한 `.claude/settings.json`의 훅은 다음 Claude 실행에서 샌드박스 밖에서 돈다.
  - 그 목록은 래퍼 모듈 한 곳에 두고, 두 래퍼가 함께 쓴다.
  - `.codex/`는 Codex가 언제 읽는지 정하지 못했다. 그래도 지키는 비용이 경로 하나이므로 목록에 넣는다.
- **받는 인자는 정해 둔다.** 래퍼가 받는 인자는 다음뿐이고, 그 밖의 인자는 거절한다. 다른 인자는 샌드박스 밖에서 무엇을 하는지 래퍼가 따질 수
  없다.
  - `app-server`와 `--listen stdio://`.
  - `--enable fast_mode`, `--disable fast_mode`.
  - 모델과 추론에 관한 `-c`: `model`, `model_reasoning_effort`, `model_reasoning_summary`, `model_verbosity`, `service_tier`,
    `features.fast_mode`.
- **Codex 버전은 0.172.0부터 받는다.** 권한 프로필과 MCP 서버의 `env_vars`는 그 버전에서 확인했다. 모르는 설정 키를 Codex가 경고만 하고 넘어가면,
  가려 둔 신원이 가려지지 않은 채 돈다. 그래서 확인한 버전보다 오래된 Codex는 거절한다.
- **MCP 서버 이름이 겹치면 거절한다.** `CODEX_HOME`의 `config.toml`에 `mcp_servers.steprail`이 있으면 띄우지 않는다. dotted key는 기존 표에
  합쳐지므로, 겹치면 두 서버의 설정이 섞인다.
- **하위 저장소의 `.git`은 막지 않는다.** 권한 프로필의 glob은 `deny`만 받는데, `deny`는 읽기까지 막아 `git status`를 깨뜨린다. 막는 것은
  저장소의 git 디렉터리다. 그것만 막아도 단계 도구 밖의 커밋은 막힌다.

## 버린 것

- **Multica처럼 macOS에서 `danger-full-access`로 두는 것.** Multica가 든 이유(seatbelt 안에서 DNS가 막힌다)는 0.172.0에서 재현되지 않았다.
- **작업 폴더의 안내 파일을 읽어 Codex에 넘기는 것.** Multica가 약속하지 않은 파일의 모양에 기대게 된다. 표지 파일은 Codex가 읽는 범위만
  정한다.
- **메서드 이름으로 고쳐 쓰는 것.** 이름이 바뀌거나 더해지면 조용히 빠진다.

## 확인할 것

이 기계에서 데몬처럼 app-server에 요청을 보내는 시험 클라이언트로, 래퍼를 거친 실행을 확인한다. 그리고 팀이 운영하는 Multica 배포에서
확인한다.

- `codex` 계열 커스텀 런타임 프로필로 등록한 `steprail-codex`의 실행에서, 저장소의 하네스와 Multica의 안내가 함께 실리는지.
- 샌드박스가 막고 여는 것이 `codex exec`에서 본 것과 같은지.
- 에이전트가 `finish_step`으로 커밋, push, 단계 보고를 마치는지.
- Linux.

## 커밋 순서

1. 이 설계 기록과 premises의 5절.
2. `steprail-cli`: 두 래퍼가 함께 지키는 에이전트 CLI의 설정 파일.
3. `steprail-cli`: `steprail-codex`의 인자, 설정, 중계.
4. 안내서, architecture, 용어 사전.
