# Steprail 구현 계획

상태: 계획, 2026-12-03. 범위는
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](../decisions/steprail-runs-on-multica-through-the-surfaces-it-promises.md)가,
지금 있는 것은 [architecture.md](../architecture.md)가 말한다.

이 목록에는 끝나지 않은 마일스톤만 있다. 끝난 마일스톤이 만든 것은 architecture.md가, 그 마일스톤이 따진 것은 그 마일스톤의 설계 기록이
말한다. 번호는 마일스톤의 이름이므로, 끝난 마일스톤이 빠져도 바뀌지 않는다. 목록의 순서가 만드는 순서다.

## 구성

지금 있는 crate는 [architecture.md](../architecture.md)가 말한다. 의존성은 처음 더하는 날의 레지스트리 버전으로 더한다
(`.claude/rules/rust.md`).

## 검증 방식

- `mise run check`는 에이전트 CLI, 네트워크, Multica 없이 도는 테스트만 돌린다. 파싱, 설정 합치기, 승인 판정처럼 입력과 출력으로 정해지는
  일을 시험한다. 가드의 시험은 거부되는 입력을 넣고 그 거부를 확인한다.
- 마일스톤이 끝나면 실제 Multica에서 확인한다. 팀이 운영하는 Multica 배포나 자체 호스팅으로 띄운 Multica의 워크스페이스에 커스텀 런타임
  프로필을 등록하고, 그 런타임의 에이전트에게 이슈를 맡긴다. 데몬의 작업 폴더 루트는 Claude Code 세션의 scratchpad 밖에 둔다. 그
  아래에서는 저장소의 하네스가 실리지 않는다. `multica repo add`가 `file://`을 거부하므로 시험 저장소는 http(s)나 ssh로 내놓는다. 찾은 것은
  [premises.md](../premises.md)에 남기고, 확인에 쓴 런타임, 에이전트, 저장소는 확인이 끝나면 지운다.
- 따질 것이 있는 마일스톤은 시작할 때 `docs/design/`에 설계 기록을 쓰고, 그 기록이 이 계획의 해당 항목을 대신한다.

## 마일스톤

### 27. 예정 범위

설계는 [planned-scopes.md](planned-scopes.md)다. 이슈가 착수 전에 고칠 범위를 메타데이터에 예정으로 선언하고, `steprail publish
--planned`와 `post_plan`이 쓴다. 범위 비교, 알림, 게시 결과, 진행 중인 작업이 예정과 바뀜을 구분해 함께 쓴다. 시험은 브랜치 없는 선언,
접두 밖의 선언, 예정만 있는 상대에 다는 알림, 예정에서 바뀜으로 넘어간 범위, 다시 선언해 뺀 범위의 철회, 진행 중인 작업의 구분이다.

### 28. 맡긴 실행의 샌드박스가 막는 일

맡긴 실행에서 브라우저 시험, 중첩 리뷰어(`claude -p`, `codex exec`), 텔레메트리 쓰기가 샌드박스 때문에 실패하는지 Claude Code와
Codex의 실행으로 먼저 잰다. 실패하면 설계 기록을 쓴다. 경로만 필요한 쓰기는 계약의 쓰기 경로로 되는지 함께 확인한다.
