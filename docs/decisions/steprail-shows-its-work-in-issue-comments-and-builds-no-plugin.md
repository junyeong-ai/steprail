---
id: steprail-decision-steprail-shows-its-work-in-issue-comments-and-builds-no-plugin
title: Steprail shows its work in issue comments and builds no plugin
status: accepted
created: 2026-11-29
---

# Steprail은 일을 이슈 댓글로 보이고, 플러그인을 만들지 않는다

## Context

메인테이너가 2026-11-29에 플랜 리비전과 승인을 설계하던 세션에서 정했다. 그때까지 Steprail의 세 번째 부분은 Multica 이슈 패널을 두는
플러그인이었다. 패널에는 플랜 리비전 사이의 차이, 사진 비교, 승인 상태를 보일 계획이었다. 세션은 Multica 저장소의 커밋 `ad746a6`을 읽고
다음을 알았다([premises.md](../premises.md)의 3절).

- 패널이 부르는 플러그인 브리지는 컨텍스트, 이슈, 댓글, 플러그인 저장소, 훅의 경로만 허용한다. 타임라인과 첨부의 바이트를 주는 길은 없다.
  그래서 패널은 승인 상태(타임라인의 status 변경)와 사진을 스스로 읽지 못한다.
- 패널의 CSP는 이미지로 `data:`와 `blob:`만 허용한다.
- 플러그인을 쓰려면 서버에 기능 플래그 `FF_PLUGINS_V1`을 켜고, 사람인 owner나 admin이 설정 화면에서 올려야 한다.

그 사이 사진 비교는 단계 보고 댓글 안의 표로 이미 보이게 됐다. 세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "Steprail의 플러그인(Multica 이슈 패널)을 계획대로 만들까? 원래 패널에 맡기려던 것은 플랜 리비전 사이의 차이, 사진 비교, 승인
  상태였다. Multica 코드를 읽어 보니 패널은 이슈와 댓글만 읽을 수 있고, timeline과 첨부 이미지의 바이트는 읽지 못한다. 그래서 사진과 승인
  상태는 패널이 스스로 보일 수 없다. 사진은 이미 단계 보고 댓글 안에 표로 보인다. 패널이 뚜렷하게 더하는 것은 플랜 리비전 사이의 차이
  정도다. 플러그인은 [팀이 운영하는 Multica]에서 기능 플래그(FF_PLUGINS_V1)를 켜고 owner나 admin이 화면에서 올려야 하고, 패널이 읽을 기계용 형식을
  버전을 매긴 계약으로 관리해야 한다."
- 보인 답: "지금은 두지 않는다 (권장)", "차이만 보이는 패널을 만든다", "마지막 마일스톤 뒤로 미룬다"
- 고른 답: "지금은 두지 않는다 (권장)". 이 답의 설명은 이렇다. "플랜 리비전과 단계 보고를 모두 댓글로 남긴다. 새 리비전 댓글에는 이전
  리비전과의 차이를 diff 블록으로 함께 싣는다. 패널, 기계용 형식 계약, 기능 플래그, 관리자 설치가 필요 없어진다. 브리지가 timeline이나
  첨부를 열면 다시 연다. 결정 기록과 AGENTS.md의 세 부분 가운데 플러그인을 다시 쓴다."

이 결정으로
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](steprail-runs-on-multica-through-the-surfaces-it-promises.md)의 부분과 표면,
[a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md](a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md)의
패널에 관한 결정,
[steprail-ships-as-source-and-leaves-the-network-to-the-organization.md](steprail-ships-as-source-and-leaves-the-network-to-the-organization.md)의
플러그인 배포를 고쳤다.

2026-12-03에 진행 중인 작업을 워크스페이스로 넓히면서 결정의 3번을 더했다. 메인테이너의 말과 고른 답은
[multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md](multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md)의
Context에, 따진 것은 설계 기록 [workspace-work-in-flight.md](../design/workspace-work-in-flight.md)에 있다.

## Decision

1. **Steprail은 플러그인을 만들지 않는다.** Steprail의 부분은 단계 도구와 래퍼다.
2. **사람이 볼 것은 이슈 댓글로 남긴다.** 단계 보고는 검사, 커밋, push, 밖의 커밋, 사진 비교를 싣는다. 플랜 리비전도 댓글로 남기고, 새
   리비전의 댓글에는 이전 리비전과의 차이를 diff 블록으로 함께 싣는다.
3. **여러 이슈를 가로지르는 진행 중인 작업은 Multica 문서로 보인다.** 사람이 `steprail work-in-flight`로 모은 것을 문서에 쓴다. 문서는
   알림을 보내지 않고 버전이 남는다. 문서는 그때 모은 사본이므로, Steprail은 그 내용으로 무엇도 판단하지 않고, 다시 쓸 때 끝의 표지만
   읽는다. 문서는 워크스페이스의 member 모두가 읽으므로, 이름으로 고른 프로젝트 가운데 워크스페이스 전체에 보이는 것만 싣고, 그 밖에서 온
   이슈는 키로만 적는다.

## Consequences

- 팀이 운영하는 Multica에서 기능 플래그를 켜거나, owner나 admin이 플러그인을 올릴 일이 없다. 패널의 빌드 도구도 두지 않는다.
- 단계 보고는 사람이 읽는 글이다. 패널이 읽을 기계용 형식이 없으므로, 그 형식의 계약도 없다.
- 리뷰하는 사람은 Multica 이슈 화면의 댓글에서 플랜, 그 차이, 단계, 사진을 본다. 승인은 사람이 보드에서 이슈를 옮기는 것이므로, 이슈의
  status와 타임라인에 보인다.
- 운영자는 워크스페이스의 진행 중인 작업을 문서 하나에서 본다. 문서는 부를 때만 다시 쓰이므로, 주기적으로 다시 쓰려면 그 사람의 기계에서
  cron이나 launchd로 명령을 돌린다. 내용이 지난번과 같으면 쓰지 않아 버전이 쌓이지 않는다.

## Alternatives

- **차이만 보이는 패널을 만든다.** 댓글보다 보기 좋은 화면이 생긴다. 그러나 패널의 빌드 도구, 패널이 읽는 기계용 형식의 계약, 서버의 기능
  플래그와 관리자 설치를 계속 유지해야 한다.
- **마지막 마일스톤 뒤로 미룬다.** 그동안 리비전 사이의 차이를 보일 곳이 없다.
- **단계 도구가 사진과 승인 상태를 패널이 읽을 수 있는 곳에 옮겨 둔다.** 댓글과 플러그인 저장소는 에이전트가 실행 토큰으로 쓸 수 있다. 그래서
  패널에 보인 승인 상태를 믿을 수 없다.
- **진행 중인 작업을 상위 이슈의 댓글이나 프로젝트 설명에 둔다.** 댓글은 구독한 사람의 받은편지함으로 가고, 프로젝트 설명은 모든 에이전트
  실행의 브리프에 들어간다.

## What would reopen it

- Multica의 플러그인 브리지가 패널에 타임라인이나 첨부의 바이트를 줄 때.
