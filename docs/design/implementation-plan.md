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

### 26. 게시의 경계와 거두기

설계는 [publish-bounds-and-withdrawal.md](publish-bounds-and-withdrawal.md)다. 기준 커밋의 계약이 받을 범위의 접두를 정하고, 그 밖의
범위를 낸 게시는 아무것도 쓰지 않는다. `--clear --issue <키>`가 같은 저장소의 어느 checkout에서나, 끝난 이슈에도 스냅숏을 지우고 알림을
거둔다. 두 clone이 같은 브랜치를 동시에 기록하면 번호가 작은 이슈가 갖는다. 알림을 달기 전에 알릴 상대를 스냅숏에 적고, clear는
스레드를 읽어 기록에 없는 알림까지 거둔다. 시험은 접두 밖의 범위, 브랜치가 넓힌 접두, 다른 checkout과 끝난 이슈의 clear, 두 순서의
동시 기록, 알린 뒤 스냅숏을 쓰지 못한 게시와 그 뒤의 게시와 clear다.

### 27. 예정 범위

이슈가 착수 전에 고칠 범위를 선언한다. 스냅숏은 checkout이 지금 바꾼 것의 관찰이라 게시를 멈추면 만료되지만, 예정 범위는 이슈의
의도이므로 일이 끝날 때까지 남는다. 그래서 스냅숏과 따로 이슈 메타데이터에 두고, `steprail publish`와 `post_plan`이 쓴다. 진행 중인
작업과 범위 알림은 예정과 바뀜을 구분해 함께 쓰고, 26번의 접두로 거른다. 이슈 설명의 글에서 범위를 읽지 않는다. 시작할 때 설계 기록을
쓴다.

### 28. 맡긴 실행의 샌드박스가 막는 일

맡긴 실행에서 브라우저 시험, 중첩 리뷰어(`claude -p`, `codex exec`), 텔레메트리 쓰기가 샌드박스 때문에 실패하는지 Claude Code와
Codex의 실행으로 먼저 잰다. 실패하면 설계 기록을 쓴다. 경로만 필요한 쓰기는 계약의 쓰기 경로로 되는지 함께 확인한다.
