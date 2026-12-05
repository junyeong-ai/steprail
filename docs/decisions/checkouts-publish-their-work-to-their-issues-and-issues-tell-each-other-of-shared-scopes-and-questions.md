---
id: steprail-decision-checkouts-publish-their-work-to-their-issues-and-issues-tell-each-other-of-shared-scopes-and-questions
title: Checkouts publish their work to their issues before a push, and issues tell each other of shared scopes and questions in comments
status: accepted
created: 2026-12-04
---

# checkout은 push 전의 일을 자기 이슈에 게시하고, 이슈들은 같은 범위와 물음을 댓글로 서로 알린다

## Context

메인테이너가 2026-12-04에 정했다. 그때 21번 마일스톤은 저장소 계약의 명령이 낸 범위를 플랜 리비전에 담는 것이었다. 들이려는 다른
저장소의 관제 세션은 Steprail의 `steprail mcp`를 모델 없이 직접 구동해 시험하고 자기 저장소의 기록을 조사한 뒤, 그 저장소의 운영자가 정한
작업 공유의 구조에 따라 정식 요청 셋을 보냈다. 세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "[들이려는 다른 저장소의 관제 세션]가 실측 뒤 정식 요청 셋을 보냈다. (1) MCP 밖의 명령(clone마다 도는 게시기가 부름)이 push나 플랜 없이
  이슈에 지금 바뀐 경로와 저장소가 낸 key를 올리고 갱신한다. 기존 브랜치를 checkout 이동 없이 묶고, 저장소가 다른 같은 이름 브랜치를
  구분한다(지금 19번은 workspace 전체에서 이름으로 찾아 구분하지 못한다). (2) 같은 key나 실질적인 경로 겹침을 양쪽 이슈에 한 번씩
  알리고, 겹침이 사라지면 철회로 보인다. 막지는 않는다. (3) 단말에서 다른 이슈에 출처를 밝힌 문의를 남기고 접수를 받으며, 못 본 댓글을
  재시작에 영향받지 않게 읽는 명령을 둔다. 지금 Steprail은 단계 도구(MCP)와 래퍼가 제품 범위다. 어디까지 받을까?"
- 보인 답: "셋 다, 21번을 대체해 설계부터 (권장)", "게시만 먼저", "받지 않음, 21번 원안"
- 고른 답: "셋 다, 21번을 대체해 설계부터 (권장)". 이 답의 설명은 이렇다. "범위 결정 기록을 고치고, 21번(플랜 리비전의 key)을
  게시→알림→문의·읽기의 마일스톤 셋으로 바꾼다. 셋을 한 설계 기록에서 함께 따지고, 구현은 게시부터 하나씩 올린다. 방식은 Steprail이 한
  번 도는 명령을 주고, 주기 실행은 저장소가 맡는 것이다. 비용이 가장 크지만, 로컬 작업 공유·충돌 감지·문의라는 새 기준을 모두 다룬다."

세션은 Multica v0.14.0의 소스에서 이 일이 기대는 동작을 읽었다(premises.md의 [이슈 메타데이터](../premises.md#이슈-메타데이터)와 [댓글](../premises.md#댓글)). 메타데이터는 키 하나씩만 한 번에
쓰이고, 값이 바뀔 때마다 이슈의 활동 시각을 올린다. 받은편지함의 읽음은 받는 사람마다 있고, 웹에서 이슈를 열면 읽음이 된다. 댓글을 쓴
사람 자신에게는 항목이 오지 않는다. 사람의 최상위 댓글은 에이전트가 맡은 이슈의 그 에이전트를 깨운다. 따진 것은 설계 기록
[sharing-work-across-issues.md](../design/sharing-work-across-issues.md)에 있다.

세션은 그 답대로 설계를 쓰고, 들이려는 두 저장소의 세션에게 인터페이스를 보내 검토를 받았다. 검토로 더하거나 바꾼 것은 설계 기록이
말한다. 세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "게시·범위 알림·문의(21~23번)의 설계를 브랜치 docs/sharing-work-across-issues에 썼고, [들이려는 두 저장소의 세션]의 검토를 모두
  반영했다. 핵심은 다섯이다. ① `steprail publish`가 push 전의 바뀐 경로와 계약의 [scopes] 명령이 낸 범위를 이슈 메타데이터에 스냅숏으로
  쓴다. 주기는 저장소의 훅이나 launchd가 정하고, 유효 기간은 호출자가 준다. ② 범위가 같은 이슈끼리 상대 이슈에 댓글로 한 번씩 알리고,
  범위가 늘면 그 스레드에 답글을, 안 겹치면 철회를 단다. 경로 겹침만으로는 알리지 않는다. 공용 파일 때문에 거의 모든 쌍이 겹치기 때문이고,
  요청한 쪽 운영자도 같은 결정을 했다. ③ `steprail ask`가 다른 이슈에 출처를 밝힌 문의를 단다. 답은 그 스레드에 달리고, 물은 세션의 새
  댓글이 된다. ④ 새 댓글은 세션 메모리가 아니라 checkout에 둔 '읽은 자리'부터 읽는다. 그래서 재시작하거나 다른 세션이 보고해도 놓치지
  않는다. ⑤ 저장소를 Multica의 동일성 규칙으로 구별해, 다른 저장소의 같은 이름 브랜치를 따로 본다. Steprail이 checkout에 남기는 것(읽은
  자리, clone id)이 늘고, 공개 계약 steprail.toml에 [scopes]가 더해진다. 이 설계를 받아들일까?"
- 보인 답: "받아들이고 21번 구현 시작 (권장)", "설계를 더 다듬는다"
- 고른 답: "받아들이고 21번 구현 시작 (권장)"

2026-12-05에 메인테이너가
[repositories-that-commit-with-their-own-tooling-share-their-work-through-steprail-and-keep-their-board-in-multica.md](repositories-that-commit-with-their-own-tooling-share-their-work-through-steprail-and-keep-their-board-in-multica.md)에서
스냅숏의 경로를 계약으로 빼게 하고, 비교 대상에서 빠진 이슈가 남긴 알림에 답글로 알리게 정해 결정 2번과 3번을 고쳤다.

같은 날 들이려는 다른 저장소의 세션이 v0.3.0의 게시에서 넷을 알렸다. 세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "[들이려는 다른 저장소의 세션]이 v0.3.0의 게시(steprail publish)에서 지적 넷을 보냈고, 운영자 방향('provider에서 고친 뒤
  연동')에 따라 우회 설계 없이 답을 기다린다. 코드로 확인한 상태는 이렇다. ① 범위 명령은 작업 트리의 스크립트로 돌고 어떤 범위
  문자열이든 받는다(검사와 같은 신뢰 모델, 의도대로지만 [그 저장소]는 승인한 범위 목록 밖의 값이 써지는 것을 막고 싶다). ② --clear는
  --issue를 받지 않아 지울 이슈를 고정할 수 없고, 끝난 이슈는 지우지 못해 병합된 이슈의 범위 알림이 상대 이슈에 남는다. ③ 두 clone이
  동시에 같은 브랜치를 기록하면 둘 다 기록되고, 그 뒤로 그 브랜치의 모든 호출이 '여러 이슈가 기록한다'로 거절된다. ④ 메타데이터 쓰기가
  실패해 기록되지 못한 범위 알림은 clear로도, 범위가 갈라진 뒤의 게시로도 거둬지지 않는다(실제 결함). 어디까지 Steprail이 고칠까?"
- 보인 답: "넷 다 26번으로, v0.5.0 (권장)", "결함과 빈틈만(②④), ①③은 [그 저장소]에", "④만 고친다"
- 고른 답: "넷 다 26번으로, v0.5.0 (권장)". 이 답의 설명은 이렇다. "① 기준 커밋의 계약 [scopes]가 받는 범위 접두를 선언하고 그 밖의
  범위가 나오면 게시가 아무것도 쓰지 않는다(steprail.toml에 필드 추가). ② publish --clear --issue <키>를 같은 저장소의 어느 checkout에서나,
  끝난 이슈에도 부를 수 있게 한다. ③ 브랜치를 기록한 뒤 다시 읽어, 같은 브랜치를 기록한 다른 이슈가 있으면 번호가 작은 이슈가 갖고 진
  쪽은 기록을 지우고 거절한다(진 이슈를 닫는 것은 만든 쪽). ④ 알림을 달기 전에 의도를 스냅숏에 기록하고, clear는 상대 이슈의 실제 알림을
  찾아 거둔다."

이 답으로 결정 2번과 3번을 고치고,
[an-issue-records-its-branch-and-steprail-names-a-new-one-for-its-key.md](an-issue-records-its-branch-and-steprail-names-a-new-one-for-its-key.md)의
결정 3번에 동시 기록의 판정을 더했다. 따진 것은 설계 기록 [publish-bounds-and-withdrawal.md](../design/publish-bounds-and-withdrawal.md)에 있다.

같은 날 들이려는 다른 저장소의 세션 하나가, 착수 전에는 고칠 범위가 보이지 않는다고 알렸다. 세션이 물은 질문과 메인테이너가 고른 답은
다음과 같다.

- 질문: "[들이려는 다른 저장소의 세션]이 요청했다. 묶음이 아직 손대지 않은 단위를 착수 전에 선언할 길이 없어서, 두 묶음이 같은 단위를
  고칠 계획이어도 한쪽이 실제로 바꾸기 전까지는 범위 알림과 work-in-flight가 겹침을 보지 못한다. 지금은 이슈 설명에 단위를 적고
  조정자가 손으로 대조한다. 예정 범위를 어떻게 다룰까?"
- 보인 답: "이슈에 선언하는 길을 27번으로 (권장)", "저장소의 범위 명령에 맡긴다", "지금은 받지 않는다"
- 고른 답: "이슈에 선언하는 길을 27번으로 (권장)". 이 답의 설명은 이렇다. "26번 뒤에 설계 기록을 쓰고 만든다. 예정 범위를 스냅숏(만료되는
  checkout의 관찰)과 따로 이슈 메타데이터에 두고, steprail publish나 post_plan이 쓴다. work-in-flight와 범위 알림이 '예정'과 '바뀜'을
  구분해 함께 쓰고, ①의 허용 접두로 걸른다. 착수 전 겹침을 도구가 본다."

이 답으로 결정 3번에 예정 범위를 더했다. 따진 것은 설계 기록 [planned-scopes.md](../design/planned-scopes.md)에 있다.

이 결정으로
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](steprail-runs-on-multica-through-the-surfaces-it-promises.md)의 부분,
[multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md](multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md)의
겹침, [an-issue-records-its-branch-and-steprail-names-a-new-one-for-its-key.md](an-issue-records-its-branch-and-steprail-names-a-new-one-for-its-key.md)의
브랜치 기록을 고쳤다.

## Decision

1. **`steprail` 명령은 MCP 밖에서도 checkout의 일을 Multica에 나눈다.** `steprail publish`는 이 checkout의 일을 이슈에 게시하고,
   `steprail ask`는 다른 이슈에 묻고, `steprail new-comments`는 못 본 댓글을 읽는다. 언제 부를지는 사람과 저장소의 도구가 정한다.
   Steprail은 데몬을 두지 않는다.
2. **push 전의 일은 checkout이 이슈 메타데이터에 스냅숏으로 게시한다.** 스냅숏은 범위와 바뀐 경로를 담고, 게시한 쪽이 정한 때까지만
   유효하다. 저장소의 계약은 경로를 빼고 그 수만 싣게 할 수 있다. 한 이슈의 스냅숏은 한 checkout이 쓰고, 일을 넘겨받는 checkout은 그것을
   명시해 가져온다. 스냅숏을 지우고 그 알림을 거두는 일은 같은 저장소의 어느 checkout에서나 이슈를 지정해 하고, 끝난 이슈에도 한다.
   메타데이터는 누구나 쓸 수 있으므로, 스냅숏은 보이고 알리는 데만 쓰고 승인이나 단계를 판단하는 데 쓰지 않는다.
3. **범위는 저장소가 정하고, 범위가 같은 이슈끼리 상대 이슈에 댓글로 알린다.** 계약이 범위를 내는 명령을 선언하고, 기준 브랜치의 계약은
   받을 범위의 접두를 정할 수 있다. 이슈는 착수 전에 고칠 범위를 예정으로 선언할 수 있고, 예정 범위는 바뀐 범위와 구분되어 함께 비교된다. 그 밖의 범위를 낸 게시는 아무것도 쓰지 않으므로, 브랜치 하나가 받을 범위를 넓히지 못한다. 같은 프로젝트의
   이슈와 같은 저장소를 기록한 이슈를 비교하고, 게시할 때마다 비교한다. 각 이슈는 상대 이슈에만 알림을 달고, 범위마다 양쪽이 처음 낸 때를
   적는다. 나누는 범위가 늘면 그 알림의 스레드에 답글을 달고, 범위를 더는 나누지 않으면 철회한다. 비교 대상에서 빠진 이슈가 이 이슈에
   남긴 알림에는 더 성립하지 않는다고 알린다. 경로의 겹침은 알리지 않고 지금처럼 사실로 보인다. 아무것도 막지 않는다.
4. **다른 이슈에 묻는 것은 그 이슈의 댓글이고, 답은 그 스레드다.** 새 댓글은 checkout이 이슈마다 둔 읽은 자리부터 읽는다. 받은편지함의
   읽음은 사람의 것이므로 쓰지 않는다.
5. **저장소는 Multica가 같은 저장소를 판단하는 규칙으로 구별한다.** 브랜치 하나에는 저장소마다 끝나지 않은 이슈 하나를 둔다. 겹침은 같은
   저장소의 이슈끼리 보고, 이슈 옆에서는 프로젝트가 달라도 같은 저장소의 이슈를 모은다.

## Consequences

- 저장소는 게시를 언제 부를지 정한다. 게시하지 않는 checkout은 지금처럼 push한 브랜치로만 보인다. Multica 실행은 게시하지 않는다.
- 스냅숏이 바뀔 때와 유효 기간의 절반이 지날 때마다 이슈의 활동 시각이 바뀐다.
- 범위 알림과 문의는 게시하거나 물은 사람의 이름으로 달린다. 사람에게는 Multica가 구독과 받은편지함의 규칙대로 알린다. 사람이 에이전트가
  맡은 이슈에 물으면 그 에이전트가 깨어난다.
- checkout에 Steprail이 남기는 것이 는다. 이슈마다 읽은 자리와 clone의 id다. 잃어도 Multica와 git의 사실은 그대로이고, 읽은 자리를 잃은
  checkout은 최신 보고 뒤부터 다시 읽는다. 잠금, 점유, 원장 같은 공유 상태는 여전히 두지 않는다.
- 공개 계약 `steprail.toml`에 `[scopes]`와 그 접두가 더해진다.

## Alternatives

- **21번 원안대로 플랜 리비전에 범위를 담는다.** 플랜을 올려야만 범위가 바뀌고, push 전의 일은 보이지 않는다.
- **게시만 먼저 만든다.** 보드에서 보는 데까지만 열리고, 겹침은 사람이 찾아야 한다.
- **받지 않는다.** 들이려는 저장소가 같은 기능을 자기 도구로 따로 만든다.
- **경로가 겹쳐도 알린다.** 참고한 저장소들에서 파일 단위의 겹침은 공용 파일 때문에 거의 모든 쌍에서 나왔다
  ([multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md](multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md)).
  요청한 저장소의 운영자도 같은 파일 같은 약한 신호는 보드에만 두기로 정했다.
- **받은편지함의 읽음을 읽은 자리로 쓴다.** 사람이 읽은 것과 에이전트에게 보인 것이 섞이고, 읽음으로 표시하면 사람의 받은편지함이 바뀐다.

## What would reopen it

- Multica가 메타데이터에 조건부 쓰기나 여러 키를 한 번에 쓰는 길을 주거나, 메타데이터 쓰기가 활동 시각을 바꾸지 않게 될 때.
- Multica가 위치부터 이어 읽는 이벤트를 CLI로 줄 때. 그러면 주기 게시와 읽은 자리를 다시 본다.
- 범위 알림 대부분이 철회되거나, 알림 뒤에 플랜 리비전이 상대를 관계로 적지 않을 때.
