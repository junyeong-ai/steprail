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

10번은 끝난 9번, 11~13번과 함께 하나를 겨냥한다. 여러 저장소의 작업이 한 Multica 워크스페이스에 모일 때, 사람이 Multica만 보고도 전체 작업과
그 진행, 충돌과 중복을 이해하게 하는 것이다. 화면은 Multica의 이슈, 문서, 댓글이고, Steprail은 따로 페이지를 띄우거나 플러그인을 만들지 않는다.
Steprail이 보이는 것은 사실이다. 경로의 겹침, 차단 관계, 검사 결과, 풀 리퀘스트가 그렇다. 중복이나 충돌이라는 판단은 에이전트가 플랜
리비전에 적고 사람이 정한다. 마일스톤마다 설계 기록이 판정 지표를 둔다.

### 10. 읽히는 이슈 보고

Steprail이 이슈에 다는 모든 댓글이 같은 틀을 따른다. 첫 줄은 알림에 그대로 보이는 평문이고, 사람이 할 일이 그 아래에 온다. 풀 리퀘스트를
열 때는 검토 요약을 남긴다. 설계는 [readable-issue-reports.md](readable-issue-reports.md)다.

21~23번은 push 전의 일과 이슈 사이의 물음을 Multica에서 나눈다. 셋의 설계는 하나의 기록
[sharing-work-across-issues.md](sharing-work-across-issues.md)에 있고, 이 순서로 하나씩 만든다.

### 21. 게시

`steprail publish`가 checkout의 바뀐 경로와 저장소 계약이 낸 범위를 이슈 메타데이터에 스냅숏으로 쓰고, 진행 중인 작업이 그것을 읽는다.
이슈는 브랜치 옆에 저장소를 기록하고, 같은 이름의 브랜치를 저장소마다 구별한다.

### 22. 범위 알림

게시가 같은 프로젝트의 유효한 스냅숏과 범위를 비교해, 범위를 나누는 상대 이슈에 알리고 나누지 않게 되면 철회한다.

### 23. 문의와 새 댓글

`steprail ask`와 `ask_issue`가 다른 이슈에 묻고, 새 댓글은 checkout의 읽은 자리부터 그 답까지 읽는다.
