# Steprail 구현 계획

상태: 계획, 2026-11-29. 범위는
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](../decisions/steprail-runs-on-multica-through-the-surfaces-it-promises.md)가,
지금 있는 것은 [architecture.md](../architecture.md)가 말한다.

이 목록에는 끝나지 않은 마일스톤만 있다. 끝난 마일스톤이 만든 것은 architecture.md가, 그 마일스톤이 따진 것은 그 마일스톤의 설계 기록이
말한다. 번호는 마일스톤의 이름이므로, 끝난 마일스톤이 빠져도 바뀌지 않는다.

## 구성

| 크레이트 | 맡는 일 | 의존하는 크레이트 |
| --- | --- | --- |
| `steprail-contract` | Steprail이 버전을 매기는 형식: 저장소 계약 `steprail.toml`, 사진 목록, 트레일러, 단계 보고. 스키마를 `contracts/`에 렌더링한다 | 없음 |
| `steprail-multica` | Multica의 약속된 표면: integration contract인 환경 변수 다섯 개와, `multica` CLI 호출과 그 JSON 출력 | 없음 |
| `steprail-cli` | 바이너리 셋과 그 일. 래퍼 `steprail-claude`·`steprail-codex`, 단계 도구를 띄우는 `steprail mcp` | 위의 둘 |

- 경계는 그것이 지켜 주는 것이 있는 곳에만 둔다. 계약은 하네스 도구와 다른 커밋의 플러그인이 읽으므로, 실행 코드를 끌어들이지 않는다. Multica는
  빨리 바뀌는 바깥 플랫폼이므로, 그 변화가 `steprail-multica` 안에서 끝나게 한다.
- git은 `git` CLI로 부른다. 소유자의 자격 증명 도우미와 Multica가 만든 checkout을 그대로 써야 하기 때문이다.
- 플러그인은 `plugin/`에 둔다. 빌드 도구는 5번 마일스톤에서 정한다.
- 의존성은 처음 더하는 날의 레지스트리 버전으로 더한다(`.claude/rules/rust.md`). 지금 예상하는 것은 `serde`, `serde_json`, `toml`,
  `schemars`, `thiserror`, `anyhow`, `clap`, `rmcp`(MCP 서버), `tokio`, `sha2`다.

## 검증 방식

- `mise run check`는 에이전트 CLI, 네트워크, Multica 없이 도는 테스트만 돌린다. 파싱, 설정 합치기, 승인 판정처럼 입력과 출력으로 정해지는
  일을 시험한다. 가드의 시험은 거부되는 입력을 넣고 그 거부를 확인한다.
- 마일스톤이 끝나면 실제 Multica에서 확인한다. Multica의 docker compose로 자체 호스팅한 서버에 커스텀 런타임 프로필을 등록하고, 그 런타임의
  에이전트에게 이슈를 맡긴다. `multica repo add`가 `file://`을 거부하므로 시험 저장소는 http(s)나 ssh로 내놓는다. 찾은 것은
  [premises.md](../premises.md)에 남긴다.
- 따질 것이 있는 마일스톤은 시작할 때 `docs/design/`에 설계 기록을 쓰고, 그 기록이 이 계획의 해당 항목을 대신한다.

## 마일스톤

### 1. 공개 계약의 틀

`steprail-contract`와 `contracts/`를 만든다. 저장소 계약은 `version`을 먼저 읽고, 모르는 키를 거부하고, 값마다 형식을 확인해 오류에 위치를
담는다. 필드는 그것을 읽는 마일스톤에서 더한다. 이번에는 2번이 읽는 `[[setup]]`과 `[[writable]]`만 둔다.

- `cargo xtask`가 스키마를 `contracts/`에 렌더링하고(`mise run contracts`), `cargo xtask check`는 커밋된 스키마가 낡으면 실패한다.
- `.claude/rules/contracts.md`에 버전 규칙을 적는다. v0은 호환되지 않게 바뀔 수 있고, v1부터는 옛 독자가 무시할 수 있는 필드와 변형만 더한다.
- 첫 crate이므로 `docs/architecture.md`의 "Where a new part goes"를 따른다.

### 2. Claude 래퍼

`steprail-multica`와 `steprail-claude`를 만든다. 이 마일스톤이 끝나면, Steprail 런타임의 에이전트에게 맡긴 이슈가 샌드박스 안의 Claude
Code로 돈다.

- `MULTICA_TASK_ID`가 없으면, 즉 데몬의 버전 확인이나 모델 확인이면 받은 인자 그대로 `claude`를 `exec`한다. 래퍼는 어느 경우에도 stdout에
  쓰지 않는다.
- 실행이면 다음 순서로 한다. CLI로 이슈의 프로젝트에서 저장소를 정하고, `multica repo checkout`으로 checkout한다. 기준 커밋을 정하고 그
  커밋의 `steprail.toml`을 읽는다. 준비 명령을 샌드박스 밖에서 돌린다. 샌드박스 설정을 만들고 `claude`를 `exec`한다.
- 데몬이 넘긴 `--settings`와 `--mcp-config`는 Steprail의 것과 한 파일로 합친다. 그 밖의 인자는 모르는 것이라도 그대로 넘긴다.
  `--permission-mode bypassPermissions --permission-prompts none --setting-sources project`를 붙인다.
- 샌드박스 설정은 결정 기록 둘이 정한 대로 만든다
  ([agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md](../decisions/agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md),
  [agents-write-outside-the-workdir-only-where-steprail-toml-declares-and-cannot-read-infrastructure-identities-or-the-multica-sign-in.md](../decisions/agents-write-outside-the-workdir-only-where-steprail-toml-declares-and-cannot-read-infrastructure-identities-or-the-multica-sign-in.md)).
  `.git`이 디렉터리인 checkout과 파일인 checkout을 모두 막는다.
- 정할 것:
  - 기준 커밋을 무엇으로 정할지. 실행 브랜치와 기준 브랜치의 merge-base가 후보다.
  - `steprail.toml`이 없는 저장소를 어떻게 다룰지. 선언된 명령이 없는 계약으로 돌리되 그 사실을 이슈에 알리는 쪽이 후보다.
  - 준비 명령이 실패했을 때 무엇을 남길지.
- `docs/guides/`에 데몬 기계에 설치하고 런타임 프로필을 등록하는 안내를 쓴다.
- 실제 Multica에서 확인할 것:
  - 실행 안에서 `~/.ssh`와 `~/.multica` 읽기, 작업 폴더 밖 쓰기, git 디렉터리 쓰기가 거부되는지. 테스트 실행 같은 일반 작업은 되는지.
  - 실행 기록과 결과 댓글이 래퍼 없이 돌린 실행과 같은지.
  - `~/.multica`를 가려도 에이전트의 `multica` CLI가 실행 토큰과 작업별 설정으로 도는지.
  - `multica repo checkout`이 실제로 만드는 checkout의 모양.
  - 데몬의 settings 정책이 켜졌을 때 합친 `--settings`가 적용되는지.

### 3. 단계 도구

`steprail mcp`를 만든다. 래퍼가 `--mcp-config`로 등록하고, 에이전트 CLI가 샌드박스 밖에서 띄운다. 이 마일스톤이 끝나면 단계마다 검사를 지난
커밋이 트레일러를 달고 push되고, 이슈에 단계 보고가 남는다.

- 저장소 계약에 `[[checks]]`(`when` 포함)를 더한다. 단계 도구는 검사가 실패하면 커밋하지 않고, 실패한 검사와 그 출력을 에이전트에게 돌려준다.
- 단계 커밋에 트레일러를 단다. 트레일러의 형식은 공개 계약으로 `contracts/`에 낸다.
- 단계 보고는 `multica issue comment add`로 올린다. 보고의 기계가 읽는 부분은 버전을 매긴 계약이다. 플러그인은 데몬마다 다른 Steprail 커밋이
  쓴 보고를 읽기 때문이다
  ([steprail-ships-as-source-and-leaves-the-network-to-the-organization.md](../decisions/steprail-ships-as-source-and-leaves-the-network-to-the-organization.md)).
- 에이전트는 MCP 서버의 `instructions`와 도구 설명으로 단계의 규칙을 받는다. 커밋, push, PR은 단계 도구가 하며, 에이전트는 파일만 고친다.
- 정할 것: 도구의 이름과 입력, 트레일러에 담을 이슈 식별자(이슈 id와 키 가운데 바뀌지 않는 것).
- 실제 Multica에서 확인할 것: 에이전트가 도구로 단계를 끝내는지, 단계 커밋과 push가 되는지, 에이전트가 직접 커밋하려 하면 막히는지, 단계 보고와
  첨부가 에이전트의 이름으로 보이는지, 실행 토큰이 실행이 끝난 뒤에도 유효한지.

### 4. 사진

저장소 계약에 `[evidence.pictures]`를 더하고, 사진 목록의 형식을 공개 계약으로 낸다. 단계 도구는 저장소의 증거 명령으로 기준 커밋과 단계
커밋의 사진을 찍는다. 그리고 해시로 사진 비교를 만들어 이슈에 첨부한다.

- 정할 것: 기준 커밋의 사진을 어디서 찍을지(샌드박스 밖의 임시 worktree와 그 준비 명령), 어느 시점에 찍을지(단계마다인지 실행이 끝날 때인지).

### 5. 플랜 리비전, 승인, 플러그인

승인은 member의 status 변경으로 받는다
([a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md](../decisions/a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md)).

- 에이전트가 단계 도구로 플랜 리비전을 이슈에 올린다. 단계 커밋에 `Steprail-Plan-Revision` 트레일러를 더한다.
- 저장소 계약에 승인 규칙 `[[approvals]]`(`of`, `by`)를 더한다. 단계 도구는 `multica issue timeline`으로 status 변경을 읽는다. 그리고 actor가
  `member`이고 최신 플랜 리비전보다 나중인 변경이 없으면, 그 리비전의 단계를 커밋하지 않는다.
- 플러그인의 이슈 패널은 플랜 리비전 사이의 차이, 사진 비교, 승인 상태를 보인다. 보이기만 한다.
- 정할 것:
  - 플랜 리비전을 이슈의 어디에 어떤 형식으로 둘지.
  - 어느 status 변경을 승인으로 볼지와 `by`가 무엇을 가리킬지.
  - 새 리비전이 생긴 뒤 다시 승인받는 흐름.
  - 패널이 첨부한 사진을 읽는 길. CSP가 `img-src`를 `data:`와 `blob:`으로 제한한다.
- 실제 Multica에서 확인할 것:
  - 실행 토큰으로 바꾼 status가 타임라인에 `agent`로 남아 승인으로 치이지 않는지. 지금은 코드로만 읽었다.
  - `system`이 바꾼 status와 리비전보다 먼저 바뀐 status도 거부되는지.
  - 패널이 플랜의 차이와 사진을 보이는지.

### 6. PR

저장소 계약에 `[pull_request]`(`open`, `merge_commit`)를 더한다. 단계 도구는 실행이 끝날 때 저장소의 명령으로 PR을 열거나 고친다. Steprail은
PR을 병합하지 않는다.

- PR 명령이 내는 주소는 http(s)만 받는다. 이 제약을 계약의 문서에 적는다.
- 브랜치나 PR 제목에 이슈 키가 있으면 Multica가 PR을 이슈에 잇는다. 이 연결이 되는지 실제 Multica에서 확인한다.

### 7. Codex 래퍼

`steprail-codex`를 만든다. 설정 수단은 `-c sandbox_mode="workspace-write"`, `-c approval_policy="never"`, 샌드박스의 네트워크, 가려 둔
신원을 막는 권한 프로필, 도구 승인을 `approve`로 둔 `mcp_servers.steprail`이다.

- 실제 Multica에서 먼저 확인할 것: 개념 증명의 에이전트가 보고한 Codex 실행 방식([premises.md](../premises.md)의 4절)과, 그 위에서 래퍼의 설정이
  적용되는지.

### 8. 겹침

같은 저장소에서 끝나지 않은 다른 이슈의 브랜치가 같은 경로를 바꾸면, 단계 보고와 패널에 그 사실을 알린다. 충돌을 예측하지는 않는다.

- 정할 것: 끝나지 않은 다른 실행을 무엇으로 알지(기준 저장소의 `agent/*` 브랜치와 `multica` CLI가 후보다), 알 수 없는 경우를 어떻게 보일지.

### 9. 예산

예산은 Steprail의 범위("가두기")에 들지만 아직 설계하지 않았다. Multica의 실행별 비용과 Claude Code의 `--max-budget-usd`로 무엇이 되는지 확인한
뒤, 누가 예산을 정할지(저장소 계약인지 데몬 소유자인지)를 정한다.
