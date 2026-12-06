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

### 29. 작업 동사

설계는 [work-verbs-and-roadmap-items.md](work-verbs-and-roadmap-items.md)다. `steprail work start | review | wait | note | land | drop`이
브랜치를 기록한 이슈를 만들거나 잇고, status를 옮기고, 단계마다 댓글 하나를 남기고, 착지하면 닫는다. dev에서 한 일을 시작부터 착지까지 동사로 돌리고,
같은 동사를 다시 불러도 status와 댓글이 한 번이며, `--branch`가 다르면 아무것도 쓰지 않는 것을 확인하면 끝난다.

### 30. 로드맵 항목

같은 설계의 둘째 부분이다. 저장소 계약의 `[roadmap]` 명령이 낸 항목마다 시작 전 이슈 하나를 맞추고, `work start --issue`나
`--parent`로 일이 그 이슈나 그 아래 하위 이슈가 된다. 추적하는 키는 명령이 하나하나 답한다. dev에서 시작 전 이슈에 단 댓글이 일을 시작한
세션에 닿는 것과, 예정 범위의 겹침이 시작 전에 보이고 상위·하위 이슈 사이에는 보이지 않는 것을 확인하면 끝난다.

### 31. 실사용 다시 재기

2026-12-20에 dev 워크스페이스의 이슈와 타임라인을 다시 읽어, 범위 알림, 문의, 새 댓글이 실제 일의 행동을 바꾼 사례를 센다. 마이그레이션
번호처럼 실제 비용을 낸 충돌을 범위로 게시하는 저장소에서는, 그런 충돌이 착지 전에 범위 알림으로 잡혔는지 본다. 결과는 동결 결정의 다시 열
조건과 견준다.

### 32. 공개 계약의 v1

도입한 저장소의 도구가 읽고 쓰는 게시 결과, 작업 동사의 결과, 로드맵 항목, 그리고 `steprail publish`, `steprail work`,
`steprail roadmap`의 인자를 v1로 고정한다. 두 저장소의 어댑터가 30번 뒤로 바뀌지 않으면 시작한다. 그 뒤로는 v1에 선택 필드와 무시할 수 있는 변형만 더한다.
