# Steprail 구현 계획

상태: 계획, 2026-11-29. 범위는
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](../decisions/steprail-runs-on-multica-through-the-surfaces-it-promises.md)가,
지금 있는 것은 [architecture.md](../architecture.md)가 말한다.

이 목록에는 끝나지 않은 마일스톤만 있다. 끝난 마일스톤이 만든 것은 architecture.md가, 그 마일스톤이 따진 것은 그 마일스톤의 설계 기록이
말한다. 번호는 마일스톤의 이름이므로, 끝난 마일스톤이 빠져도 바뀌지 않는다. 목록의 순서가 만드는 순서다.

## 구성

지금 있는 crate는 [architecture.md](../architecture.md)가 말한다. 앞으로 더할 것은 다음과 같다.

- Codex 래퍼 `steprail-codex`는 `steprail-claude`처럼 `steprail-cli`의 바이너리로 더한다.
- 플러그인은 `plugin/`에 둔다. 빌드 도구는 5번 마일스톤에서 정한다.
- 의존성은 처음 더하는 날의 레지스트리 버전으로 더한다(`.claude/rules/rust.md`). 앞으로 예상하는 것은 사진의 해시를 구할 `sha2`다.

## 검증 방식

- `mise run check`는 에이전트 CLI, 네트워크, Multica 없이 도는 테스트만 돌린다. 파싱, 설정 합치기, 승인 판정처럼 입력과 출력으로 정해지는
  일을 시험한다. 가드의 시험은 거부되는 입력을 넣고 그 거부를 확인한다.
- 마일스톤이 끝나면 실제 Multica에서 확인한다. 팀이 운영하는 Multica 배포의 워크스페이스에 커스텀 런타임 프로필을 등록하고, 그 런타임의
  에이전트에게 이슈를 맡긴다. 데몬의 작업 폴더 루트는 Claude Code 세션의 scratchpad 밖에 둔다. 그 아래에서는 저장소의 하네스가 실리지
  않는다. `multica repo add`가 `file://`을 거부하므로 시험 저장소는 http(s)나 ssh로 내놓는다. 찾은 것은 [premises.md](../premises.md)에
  남기고, 확인에 쓴 런타임, 에이전트, 저장소는 확인이 끝나면 지운다.
- 따질 것이 있는 마일스톤은 시작할 때 `docs/design/`에 설계 기록을 쓰고, 그 기록이 이 계획의 해당 항목을 대신한다.

## 마일스톤

### 4. 사진

저장소 계약에 `[evidence.pictures]`를 더하고, 사진 목록의 형식을 공개 계약으로 낸다. 단계 도구는 저장소의 증거 명령으로 기준 커밋과 단계
커밋의 사진을 찍는다. 그리고 해시로 사진 비교를 만들어 이슈에 첨부한다. 설계는 [pictures.md](pictures.md)다.

### 5. 플랜 리비전, 승인, 플러그인

승인은 member의 status 변경으로 받는다
([a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md](../decisions/a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md)).

- 에이전트가 단계 도구로 플랜 리비전을 이슈에 올린다. 단계 커밋에 `Steprail-Plan-Revision` 트레일러를 더한다.
- 저장소 계약에 승인 규칙 `[[approvals]]`(`of`, `by`)를 더한다. 단계 도구는 `multica issue timeline`으로 status 변경을 읽는다. 그리고 actor가
  `member`이고 최신 플랜 리비전보다 나중인 변경이 없으면, 그 리비전의 단계를 커밋하지 않는다. 로컬 세션에서는 그 세션을 연 사람 자신의
  변경을 치지 않는다.
- 플러그인의 이슈 패널은 플랜 리비전 사이의 차이, 사진 비교, 승인 상태를 보인다. 보이기만 한다.
- 단계 보고에 플러그인이 읽는 기계의 부분을 더하고, 그 형식을 버전을 매긴 계약으로 낸다. 플러그인은 사람마다 다른 Steprail 커밋이 쓴 보고를
  읽는다([steprail-ships-as-source-and-leaves-the-network-to-the-organization.md](../decisions/steprail-ships-as-source-and-leaves-the-network-to-the-organization.md)).
  Multica가 댓글의 HTML 주석을 보존하는지 확인하고 그 자리를 고른다.
- 팀이 운영하는 Multica를 올릴 때 dev에서 돌리는 스모크 시험을 `steprail`의 하위 명령으로 함께 만든다. 확인하는 것은 승인이 기대는 서버 동작(실행
  토큰으로 바꾼 status의 actor, 브리지가 status를 바꾸지 못하는 것, timeline의 모양)과 CLI JSON의 모양이다. 에이전트 CLI가 필요한 확인은
  넣지 않는다. 모델이 명령을 거절하기도 해서 결정적이지 않기 때문이다. 2026-11-29 메인테이너가 "승인과 함께 만든다 (권장)"를 골랐다.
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

- 실제 Multica에서 먼저 확인할 것: 개념 증명의 에이전트가 보고한 Codex 실행 방식([premises.md](../premises.md)의 5절)과, 그 위에서 래퍼의 설정이
  적용되는지.

### 8. 겹침

같은 저장소에서 끝나지 않은 다른 이슈의 브랜치가 같은 경로를 바꾸면, 단계 보고와 패널에 그 사실을 알린다. 충돌을 예측하지는 않는다.

- 정할 것: 끝나지 않은 다른 실행을 무엇으로 알지(기준 저장소의 `agent/*` 브랜치와 `multica` CLI가 후보다), 알 수 없는 경우를 어떻게 보일지.

### 9. 예산

예산은 Steprail의 범위("가두기")에 들지만 아직 설계하지 않았다. Multica의 실행별 비용과 Claude Code의 `--max-budget-usd`로 무엇이 되는지 확인한
뒤, 누가 예산을 정할지(저장소 계약인지 데몬 소유자인지)를 정한다.
