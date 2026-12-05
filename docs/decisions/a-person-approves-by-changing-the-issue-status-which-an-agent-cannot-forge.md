---
id: steprail-decision-a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge
title: A person approves by changing the issue's status, which an agent's run token cannot forge
status: accepted
created: 2026-11-29
---

# 사람은 이슈의 status를 바꿔 승인하고, 에이전트의 실행 토큰은 그것을 위조하지 못한다

## Context

2026-11-29에 정했다. 사람의 승인은 에이전트가 쓸 수 없는 곳에 남아야 한다. Multica 위에서는 그런 자리를 찾아야 했다. 그래서 개념 증명은 커스텀 런타임 프로필로 띄운 실행 안에서, 실행 토큰으로 어디에 쓸 수 있는지를
확인했다. 재현은 Multica v0.13.0에서 했고, 원인은 Multica 저장소의 커밋 `ad746a6`을 읽어 확인했다.

- **플러그인 브리지는 실행 토큰을 사람으로 받는다.** 브리지(`/api/plugin-bridge/v1`)는 실행 토큰을 런타임 소유자인 member로 받아들였다.
  - 브리지로 쓴 댓글은 `author_type=member`로 기록됐다. 같은 실행이 App API로 쓴 댓글은 `agent`로 기록됐다.
  - App API로 보면 브리지로 쓴 댓글은 진짜 member의 댓글과 구별되지 않았다. 응답에 `via_plugin_id`가 없고, `source_task_id`가 비어 있었다.
  - 브리지로 플러그인 저장소에도 썼다.
- **원인은 브리지가 머신 자격 증명을 거르지 않는 데 있다.**
  - App API의 쓰기는 `resolveActor`를 거친다. 그 함수는 실행 토큰에 서버가 찍은 표시(`X-Actor-Source: task_token`)를 보고 `agent`를 돌려준다.
  - 브리지의 `pluginSessionCaller`는 `resolveActor`를 거치지 않는다. 또 `isMachineCredentialActor`를 확인하지 않고 actor를 member로 정한다.
  - 같은 코드베이스는 머신 자격 증명을 막는 가드 `RequireHumanActor`를 두고 소유자의 결제 경로에 붙였지만, 브리지의 라우트 묶음에는 붙이지
    않았다.
- **status는 브리지로 바꿀 수 없다.** 브리지의 이슈 쓰기(`PatchPluginIssue`)는 제목과 설명만 받고(`PatchIssueRequest`에 status가 없다),
  status를 위한 플러그인 scope도 없다. App API에서 실행 토큰으로 바꾼 status는 `agent`로 기록된다. 이슈의 타임라인은 모든 활동에
  `actor_type`을 내고, `multica issue timeline`이 그것을 읽는다. status에 관한 이 사실들은 코드를 읽어 안 것이고, 승인을 구현할 때
  실행으로 확인한다.

확인한 사실과 그 방법은 premises.md의 [쓰기의 행위자](../premises.md#쓰기의-행위자)와 [status와 타임라인](../premises.md#status와-타임라인)에 있다.

그래서 승인을 남길 수 있는 자리는 member의 status 변경 하나로 좁혀졌다. 세션이 이 방식을 정했다. 메인테이너에게는 바깥으로 나가는 행동인
업스트림 보고만 물었다. 두 답 모두 승인을 status 방식으로 설계한다는 전제를 달고 있었다.

- 질문: "브리지 취약점은 재현됐고, Steprail의 승인(status 방식)은 이 취약점 수정 없이도 이미 위조 불가능하다. 이 취약점을 Multica
  업스트림에 보고할까? 보고는 바깥으로 나가는 행동이다."
- 보인 답: "보고하지 않고 설계만", "업스트림에 보고"
- 고른 답: "보고하지 않고 설계만"

2026-12-05에 메인테이너가 이 저장소를 공개 저장소에 올리자고 했다.

> [이 저장소의 공개 주소] << 여길로 push 하자

이 기록은 저장소를 공개하기 전에 보고하지 않은 취약점을 다시 따지라고 적어 두었다. 그래서 세션이 물었고, 메인테이너가 답을 골랐다.

- 질문: "push하려는 [이 저장소의 공개 주소]은 공개(PUBLIC) 저장소이고 비어 있다. Steprail에는 Multica 플러그인 브리지 취약점의 재현
  기록이 있다. 실행 토큰을 가진 에이전트가 소유자 이름으로 댓글을 쓸 수 있다는 내용으로, 메인테이너 결정에 따라 Multica에 보고하지
  않았고, 결정 기록은 '이 저장소를 공개하기 전'에 이 점을 다시 따지라고 적어 두었다. 회사 식별자는 이력 전체에서 0건이다. 어떻게 할까?"
- 보인 답: "비공개로 바꾸고 push (권장)", "보고 먼저, push는 보류", "공개 그대로 push"
- 고른 답: "공개 그대로 push"

처음에는 일이 Multica 실행으로만 돌아서, 단계 도구는 늘 실행 토큰으로 썼다. 같은 날 메인테이너가 사람이 일하는 자리를 로컬 세션으로
정했다([people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md)).
로컬 세션의 단계 도구는 그 세션을 연 사람의 개인 토큰으로 쓴다. 그래서 아래 Decision 1에 로컬 세션의 규칙을 더했다.

처음에는 Steprail의 플러그인 패널이 보이기만 하고 패널의 동작은 승인으로 치지 않는다는 결정이 있었다. 같은 날 메인테이너가 플러그인을
만들지 않기로 정해서([steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md](steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md))
그 결정을 뺐다.

승인의 형식은 처음에 구현할 때 저장소 계약으로 정하기로 했다. 플랜 리비전과 승인을 설계하면서, 어느 status 변경이 승인인지는 단계 도구가
정하고 저장소 계약은 승인이 필요한지와 누구의 승인인지만 정하기로 했다([plan-revisions-and-approvals.md](../design/plan-revisions-and-approvals.md)).
그래서 아래 Decision 1과 Consequences를 고쳤다.

2026-12-03에 9번 마일스톤을 검토하다가 구멍을 찾았다. 로컬 세션과 실행은 같은 이슈 브랜치를 서로 이어받는다. 그런데 승인 판정은 단계를
커밋하는 세션의 신원만 뺐다. 그래서 로컬 세션의 에이전트가 그 사람의 신원으로 플랜을 올리고 이슈를 backlog에서 꺼낸 뒤 일을 실행에
넘기면, 실행은 에이전트로 쓰므로 그 이동을 member의 승인으로 받았다. 에이전트가 흉내 낸 승인이 세션을 바꾸는 것만으로 통한 것이다.
그래서 Decision 1에 플랜 리비전을 올린 member의 규칙을 더했다.

2026-12-04에 메인테이너가 오케스트레이터 에이전트 하나가 병렬 세션을 돌리는 경우를 물었다.

> 그리고 오케스트레이터 에이전트를 하나 두고 병렬 세션 에이전트들로 작업을 하는 상황들도 추적이돼?
>
> 가령 로컬에서 하나의 오케스트레이터를 두고 로드맵을 전체적으로 조율하면서 병렬 세션 에이전트들로 작업하고 관제하는 사용 사례등도 검토해

세션은 사람의 Multica 로그인을 쓰는 로컬 에이전트가 status를 옮기면, 맡긴 실행의 플랜이 그 사람의 승인으로 통한다는 것을 보였다. Multica는
그 이동이 개인 토큰으로 왔는지 기록하지 않으므로, 사람이 화면에서 옮긴 것과 구별되지 않는다(premises.md의 [쓰기의 행위자](../premises.md#쓰기의-행위자)).

- 질문: "사람의 Multica 로그인을 쓰는 로컬 에이전트(예: 오케스트레이터)가 이슈 status를 옮기면, 맡긴 실행의 플랜은 그 사람의 승인으로
  통한다. Multica는 그 이동이 개인 토큰으로 왔는지 기록하지 않아 Steprail이 구별할 수 없다. 어떻게 할까?"
- 보인 답: "사실대로 고치고 받아들인다 (권장)", "Multica에 기록을 제안한다", "그대로 둔다"
- 고른 답: "사실대로 고치고 받아들인다 (권장)"

## Decision

1. **승인은 member가 이슈의 status를 바꾸는 것으로 받는다.** 단계 도구는 이슈의 타임라인에서 status 변경을 읽는다. 그 변경의 actor가
   `member`이고, 그 변경이 승인할 플랜 리비전보다 나중일 때만 승인으로 본다. 에이전트(`agent`)나 Multica의 자동화(`system`)가 바꾼
   status, 플랜 리비전보다 먼저 바뀐 status는 승인이 아니다. 승인으로 보는 변경은 이슈를 backlog에서 끝나지 않은 status로 옮기는 것이다.
   Multica는 같은 이동으로 이슈를 맡은 에이전트의 실행을 시작한다. 승인이 필요한지와 누구의 승인을 받을지는 저장소 계약의 `[approval]`이
   정한다. 로컬 세션에서는 그 세션을 연 사람이 바꾼 status도 승인이 아니다. 단계 도구와
   에이전트가 그 사람의 신원으로 쓰므로, 그 변경은 에이전트가 흉내 낼 수 있다. 플랜 리비전을 올린 member가 바꾼 status도, 어느 세션이
   일을 잇든 승인이 아니다. 사람이 자기 로그인으로 돌리는 에이전트가 바꾼 status는 그 사람이 바꾼 것으로 기록되므로, 그 사람의 권한으로
   승인한다.
2. **브리지 취약점은 Multica에 보고하지 않는다.** 확인한 사실은 이 저장소에 남기고, 저장소와 함께 공개한다.
3. **런타임을 승인자가 아닌 봇 신원으로 돌리게 요구하지 않는다.** status가 이미 위조되지 않으므로 그 운영 비용을 들일 이유가 없다.

## Consequences

- 승인하는 사람은 Multica 보드에서 이슈를 옮긴다. Steprail이 따로 두는 화면이나 버튼은 없다.
- 플랜 리비전이 새로 생기면 이전의 승인은 그 리비전에 미치지 않는다. 단계 도구가 이슈를 backlog로 옮기므로, 승인하려는 사람은 다시
  backlog에서 옮긴다. 승인한 뒤에 플랜 댓글이나 이슈 설명이 바뀌어도 승인은 무효가 된다.
- 로컬 세션에서 다른 사람의 승인이 필요한 일은, 다른 member가 status를 바꿔야 진행된다.
- 사람이 자기 로그인으로 돌리는 오케스트레이터 같은 에이전트는, 맡긴 실행의 플랜을 그 사람의 이름으로 승인할 수 있다. 그 에이전트에게
  승인을 맡길지는 그 사람과 팀이 정한다.
- 실행 토큰으로는 member의 status 변경을 만들 수 없다. 데몬 소유자의 개인 토큰은 샌드박스가 가린다
  ([agents-write-outside-the-workdir-where-steprail-toml-declares-or-their-reviewer-allows-and-cannot-read-infrastructure-identities-or-the-multica-sign-in.md](agents-write-outside-the-workdir-where-steprail-toml-declares-or-their-reviewer-allows-and-cannot-read-infrastructure-identities-or-the-multica-sign-in.md)).
  Claude Code가 샌드박스 밖에서 다시 돌리는 명령에서는 거부 규칙과 분류기가 가리므로, 실행 토큰을 지우고 소유자의 로그인으로 도는
  `multica`는 분류기의 판정에 맡겨진다. 다만 이 결정이 막지 않는 의도적인 시도가 둘 있다. 하나는 가리지 않은 곳에서 소유자의 세션을
  꺼내는 것이고, 다른 하나는 승인을 건너뛰고 forge에 직접 push하는 것이다
  ([agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md](agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md)).
- 브리지 취약점이 남아 있는 동안 에이전트는 브리지로 소유자 이름의 댓글을 쓰고 플러그인 저장소에 쓸 수 있다. Steprail은 댓글의 작성자나
  플러그인 저장소의 값을 승인 판단에 쓰지 않는다.
- 이 결정은 Multica가 브리지를 고치든 고치지 않든 성립한다.
- 이 저장소가 공개되어 있으므로, 브리지 취약점에 대해 확인한 사실과 그 방법도 누구에게나 공개되어 있다.

## Alternatives

- **플러그인 저장소, 사용자 정의 속성, metadata, label에 승인을 기록한다.** 에이전트가 실행 토큰으로 쓸 수 있고, 값만으로는 누가 썼는지
  알 수 없다.
- **member의 댓글로 승인을 받는다.** 브리지로 위조되고, App API에서 진짜 member의 댓글과 구별되지 않는다.
- **플러그인 패널에 승인 버튼을 둔다.** 패널의 동작은 브리지를 거치므로 위조된다.
- **에이전트에게서 실행 토큰을 숨긴다.** Multica의 에이전트는 그 토큰으로 이슈에 쓰므로, Multica의 에이전트 모델이 깨진다.
- **브리지 경로를 걸러 내는 프록시를 둔다.** 요청이 TLS로 암호화되어 있어 경로를 볼 수 없다.
- **업스트림에 보고한다.** 메인테이너가 고르지 않았다.

## What would reopen it

- Multica의 플러그인 브리지나 플러그인 scope가 status를 바꿀 수 있게 될 때. 그러면 status도 브리지로 위조된다. Multica를 올릴 때마다 이것을
  확인한다.
- 타임라인이 status 변경의 `actor_type`을 내지 않게 되거나, 실행 토큰의 status 변경을 `agent`가 아닌 것으로 기록하게 될 때.
- Multica가 브리지에서 머신 자격 증명을 거부하게 될 때. 그러면 패널에서 승인하는 방식을 다시 따질 수 있다.
- Multica가 status 변경에 개인 토큰으로 온 것인지 기록하게 될 때. 그러면 사람이 화면에서 한 이동만 승인으로 볼 수 있다.
