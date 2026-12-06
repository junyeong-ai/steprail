---
id: steprail-decision-steprail-centers-on-showing-and-coordinating-the-work-in-flight-and-freezes-the-step-tools-that-commit-and-the-wrappers
title: Steprail centers on showing and coordinating the work in flight, and freezes the step tools that commit and the wrappers
status: accepted
created: 2026-12-06
---

# Steprail은 진행 중인 일을 보이고 조정하는 데 집중하고, 커밋하는 단계 도구와 래퍼는 동결한다

## Context

메인테이너가 2026-12-06에 정했다. 메인테이너는 이렇게 요청했다.

> 지금까지 쌓인 사례 기반으로 잘 동작하고 있고 실제 유의미한 가치나 효과적으로 다뤄지는지 동료 기획자 관점 동료 개발자 관점, 작업한
> 개발자 관점, 그리고 동료 에이전트 관점 으로 심층 분석해서 평가해

> 단편적 파편적으로 판단하지 말고 실제 사용자 관점 다양한 시나리오 기반으로 한번더 검토하고 결정하자
>
> 단편적 단기적 판단으로 부채를 남기지 않고 오탐이나 부작용의 위험은 줄이고 장기적 관점으로 가장 가치있고 효과적인 방향으로 심층
> 분석해서 작업해야돼
>
> 장기적 관점으로 부채를 남기지 말고 최적으로 가장 효과적이고 가치있는 방향으로 검토해서 제안해

세션은 dev 배포의 Multica 워크스페이스에 있는 이슈 97개와 그 타임라인 전부(2026-12-04~2026-12-06)를 읽었다. 또
[도입을 시험하는 두 저장소]의 결정 기록, 계획, 어댑터와, 두 저장소의 관제 세션이 보낸 검토, 이 저장소의 git 이력을 읽었다. 확인한
것은 다음과 같다.

- 두 저장소는 운영자의 결정으로 모든 작업에 게시를 들였다. 이슈 72개에 브랜치와 스냅숏이 기록되어 있다. 저장소마다 clone 하나가 작업
  트리 9~22개를 5~10분마다 게시하고, 이틀 동안 52개 이슈가 착지 뒤 `done`으로 옮겨졌다.
- 단계 도구가 남기는 기록(플랜 리비전, 단계 보고, 검토 요약)과 맡긴 실행은 실제 일에 쓰인 적이 없다. 워크스페이스에 남은 그 기록
  16건은 모두 세션이 만든 수락 시험 이슈에 있다. 이슈 사이의 문의는 시험 두 건뿐이고, 실제 이슈에 달린 범위 알림은 없다.
- 한 저장소는 커밋하는 도구를 보류한 이유를 결정 기록에 "전체 변경을 스테이징하는 커밋과 Steprail 자체 검사 뒤의 push·PR 절차는
  결정별 커밋과 리뷰를 거친 통합 병합을 보존하지 못한다"고 적었다. 맡긴 실행도 브라우저와 화면을 검사할 호스트 환경이 없어 보류했다.
- 실제로 비용을 낸 충돌은 마이그레이션 번호, 계약 버전, 생성 파일, 계획 파일에서 났다. 한 저장소가 잰 바로는 시간이 겹친 착지 쌍의
  23%가 파일을 공유했지만, 실제로 충돌한 것은 0.43%였다.
- `steprail-cli` 약 2.5만 줄 가운데 실제로 쓰이는 표면이 약 8.7천 줄이고, 쓰이지 않는 표면이 약 1.35만 줄이다. 쓰이지 않는 쪽도 Claude
  Code, Codex, Multica의 버전을 따라가야 한다.

세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "실사용 기록(dev 이슈 97개, 12-04~12-06)으로 보면 Steprail은 게시·작업 현황·문의 쪽만 쓰이고, 단계 도구(커밋·push·보고·승인)와
  무인 실행 래퍼는 실사용이 0이다. 두 소비 저장소는 결정 기록에 이유를 적고 이것들을 보류했다. steprail-cli 코드 2.5만 줄 중 53%가
  쓰이지 않는 쪽이다. Steprail의 다음 방향을 어떻게 할까?"
- 보인 답: "보이기·조정에 집중, 단계 도구는 동결 (권장)", "지금 범위 유지, 채택을 기다림", "단계 도구·래퍼를 걷어냄"
- 고른 답: "보이기·조정에 집중, 단계 도구는 동결 (권장)"

이 결정으로
[steprail-owns-what-crosses-checkouts-people-and-repositories-and-replaces-no-repository-engineering.md](steprail-owns-what-crosses-checkouts-people-and-repositories-and-replaces-no-repository-engineering.md)의
결정 1번과 2번을 고쳤다.

같은 날
[roadmaps-stay-in-git-and-steprail-shows-them-on-the-board-as-issues-before-the-work-starts.md](roadmaps-stay-in-git-and-steprail-shows-them-on-the-board-as-issues-before-the-work-starts.md)와
[repositories-that-commit-with-their-own-tooling-share-their-work-through-steprail-and-keep-their-board-in-multica.md](repositories-that-commit-with-their-own-tooling-share-their-work-through-steprail-and-keep-their-board-in-multica.md)의
결정으로, 1번의 중심에 로드맵 항목과, 작업 동사가 옮기는 이슈의 status가 더해졌다.

## Decision

1. **Steprail의 중심은 진행 중인 일을 보이고 조정하는 것이다.** 이슈와 브랜치를 잇는 일, 작업 동사가 옮기는 이슈의 status, push 전 작업의
   게시, 진행 중인 작업과 겹침, 범위와 범위 알림, 로드맵 항목, 이슈 사이의 문의와 새 댓글, 그리고 이것들의 공개 계약이 여기에 든다. 다음
   마일스톤은 이 안에서 고른다.
2. **커밋하는 단계 도구와 래퍼는 동결한다.** `finish_step`, 플랜 리비전과 승인, 단계 보고, `open_pull_request`와 검토 요약, 쌓기,
   증거와 사진이 커밋하는 단계 도구 쪽이다. 맡긴 실행의 래퍼, 샌드박스, 준비 명령, 쓰기 경로, 호스트 명령, `steprail-smoke`가 래퍼
   쪽이다. 동결한 것은 지우지 않고 지금처럼 동작하게 둔다. 새 기능은 더하지 않고, Multica나 에이전트 CLI가 바뀌어 깨지는 것과 보안
   결함만 고친다.
3. **동결은 기한이 있다.** 2027-01-03까지 다시 열 조건이 하나도 생기지 않으면, 동결한 것을 걷어낼지 그때 다시 정한다.

## Consequences

- 다음 일은 보이기와 조정 안에서 고른다. 실제 비용을 낸 충돌을 범위로 미리 알리는 일, 세션 밖 사람이 보드만으로 진행을 읽게 하는 일,
  저장소의 도구가 읽는 계약을 고정하는 일이다. 순서와 성공 기준은
  [implementation-plan.md](../design/implementation-plan.md)에 올린다.
- 단계 도구 가운데 커밋하지 않는 것(`open_issue`, `create_issue`, `list_work_in_flight`, `ask_issue`)은 중심에 든다.
  `steprail mcp --without-steps`가 이것만 내놓는다.
- 동결한 쪽의 안내서와 시험은 그대로 둔다. 시험은 계속 돌아서, 바깥 버전이 바뀌어 깨지면 알린다.
- 릴리스는 변경을 묶어서 낸다. 도입한 저장소는 릴리스마다 어댑터를 맞추므로, 하루에 여러 번 내면 그쪽에 재작업이 생긴다.

## Alternatives

- **지금 범위를 유지하고 채택을 기다린다.** 사람 없이 맡기는 실행을 쓸 팀이 생기면 바로 쓸 수 있다. 그러나 쓰이지 않는 1.35만 줄이 바깥
  버전 변화를 계속 따라가야 하고, 다음 마일스톤이 쓰이는 쪽과 쓰이지 않는 쪽으로 나뉜다.
- **단계 도구와 래퍼를 걷어낸다.** 유지 비용이 사라지고 제품이 좁아진다. 그러나 시험을 갖추고 동작하는 코드를 지우면 되돌리기 어렵다.
  두 저장소의 결정 기록도 맡긴 실행을 다시 볼 조건을 적어 두었다.

## What would reopen it

- 커밋과 풀 리퀘스트를 자기 도구 대신 Steprail에 맡기겠다는 저장소가 생길 때. 그러면 커밋하는 단계 도구의 동결을 푼다.
- 사람 없이 맡기는 실행을 쓸 팀이 브라우저와 화면을 검사할 호스트 환경을 갖출 때. 그러면 래퍼의 동결을 푼다.
- 2026-12-20에 다시 잰 실사용에서, 겹침 알림, 문의, 새 댓글이 실제 일의 행동을 바꾼 사례가 없을 때. 그러면 중심으로 정한 것의 가치를
  다시 따진다.
