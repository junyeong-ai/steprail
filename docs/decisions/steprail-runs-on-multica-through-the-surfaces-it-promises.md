---
id: steprail-decision-steprail-runs-on-multica-through-the-surfaces-it-promises
title: Steprail runs on Multica, through the surfaces Multica promises
status: accepted
created: 2026-11-29
---

# Steprail은 Multica 위에서, Multica가 약속한 표면으로만 돈다

## Context

메인테이너가 2026-11-29에 정했다. 조율 서버, 웹 콘솔, 워커를 스스로 갖추는 설계에서 콘솔의 배치를 고치던 중에 메인테이너는 이렇게
말했다.

> 잠깐, 지금 우리가 ui에 투자하는 작업이 너무 클거 같은데
> multica랑 연동해서 우리가 우리 고유의 가치를 살리면서 화면 콘솔은 멀티카를 활용하는 방안으로 전면 재설계 ㄱ머토해보자

> […] 이미 이렇게 제공되고 있는 https://github.com/multica-ai/multica << 를 활용하면서 그쪽에서 제공하지 못하는 한계를 우리 바이너리
> 도구로 상호 보완하는 방안으로 진행 가능할까?

세션은 Multica 저장소의 커밋 `ad746a6`(2026-11-29)을 읽었다. 읽어서 안 것은 다음과 같다.

- **Multica가 하는 것**: 이슈 보드와 프로젝트, 에이전트를 사람처럼 배정하는 일, 사람의 기계에서 에이전트 CLI를 돌리는 데몬, 실행 기록,
  실행 중인 에이전트와의 대화, 인박스, 역할과 에이전트별 실행 권한, 자체 호스팅, 웹·데스크톱·모바일 화면.
- **Multica가 하지 않는 것**: 에이전트 샌드박스(데몬 사용자의 전체 권한으로 돌리는 것이 Multica의 의도다), 저장소가 선언하는 준비·검사·
  사진·PR 명령, 구조화된 플랜과 그 승인, 단계 커밋의 트레일러, 실행 사이의 겹침, 사진 비교, 예산.
- **연동 지점**: 커스텀 런타임 프로필, 실행별 토큰을 쓰는 `multica` CLI, 버전이 있는 플러그인 매니페스트. Multica 문서는 런타임 프로필에
  주는 환경 변수 가운데 다섯 개만 "integration contract"로 표시하고, 나머지는 바뀔 수 있다고 적는다. 데몬 프로토콜과 App API는 버전을
  약속하지 않는다.
- **라이선스**: Apache 2.0에 조건을 더한 Multica License다. 조직 안에서 쓰는 것은 무료다. 화면의 Multica 로고와 이름은 지울 수 없고,
  Multica를 구성 요소로 넣은 제품을 밖에 팔려면 상용 라이선스가 필요하다.

세션은 이렇게 물었다.

> Multica 연동을 어느 방향으로 할까? Multica에는 보드·이슈·배정·데몬·31개 CLI·실행 기록·인박스가 이미 있고, 샌드박스·저장소
> 계약(검사·사진·PR)·구조화된 플랜과 승인·겹침과 시험 병합·예산은 없다. 사람 로그인은 이메일 코드와 Google OAuth뿐이고 조직 SSO는
> 없다.

보인 답은 세 가지였다. Multica 위에서 도는 도구로 다시 설계하는 길(권장), 자체 서버를 두고 Multica를 화면으로 쓰는 길, 자체 콘솔을 계속
고치는 길이다. 메인테이너는 첫 번째를 골랐다.

세션이 그 비교에서 조직 OIDC 로그인과 Slack DM 알림을 Multica에 없는 것으로 들자, 메인테이너는 이렇게 말했다.

> 이건 우리가 다룰 영역은 아니고 멀티카에서 해야할 영역인거 같은데, 우리는 우리 도구에 집중하는 방향으로 검토해줘

이어서 세션은 이 기계에 Multica를 띄워 개념 증명을 했다([premises.md](../premises.md)). 이슈를 에이전트에게 맡기면 실행이 돌고 댓글이
남았다. 에이전트가 사람의 승인을
스스로 남길 수 있는지도 확인했고, 그 결과로 승인 방식을
[a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md](a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md)에서
따로 정했다. 래퍼 위의 샌드박스, 샌드박스 밖의 커밋과 push, 이슈 게시는 구현하면서 실제 Multica에서 확인했다(premises.md의 [로컬 세션](../premises.md#로컬-세션)과 [맡긴 실행](../premises.md#맡긴-실행)).

처음에는 사람이 보고 움직이는 모든 것을 Multica에 두어, 일이 Multica 이슈에서 시작해 Multica 실행으로 돌았다. 같은 날 메인테이너는 사람이
일하는 자리를 저장소의 하네스가 실리는 로컬 세션으로 정했다
([people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md)).
그래서 아래 Decision 1과 2를 지금 성립하는 대로 고쳤다.

처음에는 이슈 패널을 두는 플러그인이 세 번째 부분이었고, 플러그인 매니페스트가 표면의 하나였다. 같은 날 메인테이너는 플러그인을 만들지 않기로
정했다([steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md](steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md)).
그래서 Decision 2와 3에서 플러그인을 뺐다.

2026-12-04에 메인테이너가 `steprail` 명령을 MCP 밖으로 넓혔다. checkout의 일을 이슈에 게시하고, 다른 이슈에 묻고, 못 본 댓글을 읽게
하는 것이다([checkouts-publish-their-work-to-their-issues-and-issues-tell-each-other-of-shared-scopes-and-questions.md](checkouts-publish-their-work-to-their-issues-and-issues-tell-each-other-of-shared-scopes-and-questions.md)). 그래서 Decision 2의 단계 도구를 고쳤다.

## Decision

1. **팀이 함께 보고 움직이는 것은 Multica가 맡는다.** 보드, 이슈, 배정, 데몬과 실행, 실행 기록, 인박스, 사람의 로그인과 알림이
   여기에 든다. Steprail은 이것들을 다시 만들지 않는다. 사람이 일하는 자리는 로컬 세션이다.
2. **Steprail은 Multica가 하지 않는 일을 두 부분으로 맡는다.**
   - 단계 도구: 에이전트 CLI가 띄우는 MCP 서버이고, 로컬 세션과 Multica 실행에서 똑같이 쓴다. 세션을 이슈에 잇고, 단계마다 저장소 계약의
     검사를 돌리고, 트레일러를 붙여 커밋하고, push하고, 이슈에 보고한다. 사진과 PR도 저장소 계약이 선언한 명령으로 만든다. 사람의
     승인을 확인하는 곳도 여기다. 사람이 볼 것은 모두 이슈 댓글로 남긴다. 같은 바이너리의 `steprail` 명령은 MCP 밖에서도
     돈다. 사람이나 저장소의 도구가 불러, 진행 중인 작업을 모으고, checkout의 일을 이슈에 게시하고, 다른 이슈에 묻고, 못 본 댓글을 읽는다.
   - 래퍼: 커스텀 런타임 프로필로 등록하는 명령이고, 사람 없이 맡긴 Multica 실행에 쓴다. 실행마다 저장소를 checkout하고, 저장소 계약의
     준비 명령을 돌리고, 샌드박스를 건 에이전트 CLI를 checkout의 루트에서 띄운다.
3. **Multica와는 약속된 표면으로만 잇는다.** 커스텀 런타임 프로필, integration contract로 표시된 환경 변수 다섯 개(`MULTICA_TOKEN`,
   `MULTICA_TASK_ID`, `MULTICA_AGENT_ID`, `MULTICA_WORKSPACE_ID`, `MULTICA_SERVER_URL`), `multica` CLI다.
   데몬 프로토콜, App API, 작업 폴더의 `.multica/` 파일처럼 약속되지 않은 것에는 직접 기대지 않는다.

## Consequences

- Multica가 바뀔 때 고칠 곳은 단계 도구와 래퍼로 한정된다. 빨리 바뀌는 바깥 프로젝트에 기대므로, Multica를 올릴 때마다
  Steprail이 기대는 동작을 다시 확인한다.
- 사람의 로그인과 알림은 Multica가 지원하는 방식을 따른다. 조직 SSO나 다른 알림 채널이 필요하면 Multica에서 풀 일이다.
- 약속된 표면에 없는 정보가 필요하면, 그 정보를 `multica` CLI로 얻는 길을 먼저 찾는다. 래퍼가 실행의 저장소를 정할 때도 작업 폴더의
  파일이 아니라 CLI로 이슈의 프로젝트를 읽는다.

## Alternatives

- **자체 서버를 두고 Multica를 화면으로 쓴다.** 서버가 강제하는 승인과 펜싱이 남는다. 그러나 작업과 이슈를 양방향으로 맞춰야
  해서 진실의 출처가 둘이 되고, 버전이 약속되지 않은 App API에 묶인다.
- **자체 콘솔을 만든다.** 바깥 의존이 없다. 그러나 Multica가 이미 가진 보드, 실행 기록, 인박스, 모바일 화면을 다시 만드는 데
  계속 투자해야 한다.
- **데몬 프로토콜을 흉내 내는 브리지를 둔다.** 자체 워커를 그대로 Multica에 붙일 수 있지만, 버전이 약속되지 않은 프로토콜에 묶인다.

## What would reopen it

- 래퍼가 런타임 프로필 아래에서 샌드박스를 걸지 못하거나, 단계 도구가 샌드박스 밖에서 커밋하고 push하지 못할 때.
- Multica가 에이전트 샌드박스나 저장소가 선언하는 검사를 스스로 하게 될 때.
- Multica의 라이선스가 조직 안 사용을 제한하는 쪽으로 바뀔 때.
- 약속된 표면이 자주 깨질 때.
