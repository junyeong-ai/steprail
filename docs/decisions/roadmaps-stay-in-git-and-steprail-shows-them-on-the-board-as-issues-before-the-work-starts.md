---
id: steprail-decision-roadmaps-stay-in-git-and-steprail-shows-them-on-the-board-as-issues-before-the-work-starts
title: Roadmaps stay in git, and Steprail shows them on the board as issues before the work starts
status: accepted
created: 2026-12-06
---

# 로드맵은 git에 두고, Steprail이 그것을 일이 시작되기 전의 이슈로 보드에 보인다

## Context

메인테이너가 2026-12-06에 정했다. 진행 중인 일에 집중하기로 정한
[steprail-centers-on-showing-and-coordinating-the-work-in-flight-and-freezes-the-step-tools-that-commit-and-the-wrappers.md](steprail-centers-on-showing-and-coordinating-the-work-in-flight-and-freezes-the-step-tools-that-commit-and-the-wrappers.md)
뒤에, 메인테이너는 이렇게 물었다.

> 각 관점 영역 기반으로 개선 영역 검토해 platform 에서는 제목이나 댓글도 개선해야하지 않을까?
>
> 그리고 작업할때만 이슈를 게시하는거야? 전체 로드맵을 올려둬야 남은 작업도 파악할수 있지 않아?
>
> 다음 사람이 작업을 이어가거나 이해하거나 조정하거나 의견을 제출하기에도 효과적인지 심층 분석해서 개선영역 검토해
>
> 그리고 단계도구를 사용하지 않는 이유는 뭔지 합리적인지 검토해서 알려줘

세션이 확인한 것은 다음과 같다.

- [도입을 시험하는 두 저장소]는 일을 시작할 때만 이슈를 만든다. 한 저장소는 활성 계획 37개 가운데 보드의 이슈와 이름이 맞는 것이
  8개이고, 로드맵 파일 27개는 git에만 있다. 다른 저장소는 작업 계획 다섯 곳의 대기 항목 39개를 git에 두고, 지금 답이 필요한 요청만
  이슈로 둔다. 기획자는 checkout 없이 남은 일을 보지 못하고, 시작 전의 일에는 의견을 남길 이슈가 없다.
- 로드맵은 그 저장소들의 하네스가 읽는 자료다. 한 저장소는 로드맵의 행 id, 등록, 측정 기한을 저장소의 검사로 지킨다. 로드맵을
  Multica로 옮기면 그 검사를 Multica 위에 다시 만들어야 하고, 일을 끝내는 커밋과 항목의 종료가 갈라진다.
- Steprail은 이미 시작 전 이슈를 진행 중인 작업에 넣고, 이슈의 예정 범위를 범위 알림에서 비교한다. 시작 전의 일이 보드에 없어서
  쓰이지 않았다.

세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "두 도입 저장소는 일을 시작할 때만 Multica 이슈를 만들어서, 남은 일(Platform의 활성 계획 37개 중 29개 이상, Hub의 대기 항목
  39개)이 보드에 없다. 로드맵은 저장소 검사가 읽는 하네스 자료라 git에 둔 채로는 기획자가 남은 일을 보지 못하고, 시작 전 일에 의견을 낼
  자리도 없다. 어떻게 할까?"
- 보인 답: "한 방향 동기화 명령을 설계 (권장)", "각 저장소가 자기 도구로 동기화", "로드맵을 Multica로 옮김", "지금처럼 진행 중인 일만"
- 고른 답: "한 방향 동기화 명령을 설계 (권장)"

질문에 쓰인 Platform과 Hub는 [도입을 시험하는 두 저장소]의 이름이다.

이 결정으로
[repositories-that-commit-with-their-own-tooling-share-their-work-through-steprail-and-keep-their-board-in-multica.md](repositories-that-commit-with-their-own-tooling-share-their-work-through-steprail-and-keep-their-board-in-multica.md)의
결정 2번을 고쳤다.

## Decision

1. **로드맵의 원본은 저장소의 git이고, Steprail은 그것을 보드로 한 방향으로만 옮긴다.** 저장소 계약이 선언한 명령이 로드맵 항목을 내면,
   Steprail이 항목마다 이슈 하나를 만들고 맞춘다. 보드에서 로드맵을 고쳐 git으로 가져오는 길은 두지 않는다.
2. **무엇이 항목인지는 저장소가 정한다.** Steprail은 저장소의 로드맵 형식을 읽지 않고, 명령이 낸 항목만 다룬다. 시작할 수 있는 일
   하나가 항목 하나가 되게 하는 것을 권한다.
3. **일이 시작되면 그 이슈가 그대로 일의 이슈가 된다.** 시작 전에 달린 의견과 예정 범위가 일과 같은 이슈에 남는다. 시작한 뒤의 제목,
   설명, status, 예정 범위는 일의 흐름이 맡고, Steprail은 항목이 끝났거나 철회됐다고 할 때만 이슈를 닫는다.
4. **사람이 보드에서 옮긴 status는 되돌리지 않는다.** git과 어긋나면 알린다. 시작 전 이슈의 제목과 설명은 원본을 따르고, 이슈는 원본을
   고치라고 적는다.
5. **명령이 내지 않은 항목의 이슈는 닫지 않는다.** 닫는 것은 명령이 그 항목을 끝났거나 철회됐다고 낼 때뿐이다. 명령의 결함 하나가
   보드의 일을 한꺼번에 닫지 않게 하려는 것이다.

## Consequences

- 저장소 계약에 로드맵 명령이, 공개 계약에 그 명령이 내는 항목과 동기화의 결과가, 명령에 `steprail roadmap`이 더해진다. 어떻게 하는지는
  [roadmap-items-on-the-board.md](../design/roadmap-items-on-the-board.md)가 정한다.
- 로드맵이 따로 없는 저장소는 이 명령을 쓰지 않는다. 그런 저장소의 로드맵은 처음부터 Multica의 이슈다.
- 일을 시작하는 저장소의 도구와 세션은 새 이슈를 만드는 대신 항목의 이슈를 찾아 잇는다.

## Alternatives

- **각 저장소가 자기 도구로 동기화한다.** 같은 일(만들고 고치고 닫기, 중복 막기, 예정 범위 쓰기)을 저장소마다 짠다. 예정 범위는
  Steprail이 형식을 정한 메타데이터라, 저장소가 직접 쓰면 그 형식에 묶인다.
- **로드맵을 Multica로 옮긴다.** 원본이 하나가 되지만, 저장소가 로드맵에 건 검사와 하네스의 문맥 선택을 Multica 위에 다시 만들어야
  하고, 계획을 읽을 때마다 Multica에 닿아야 한다.
- **Steprail이 흔한 로드맵 형식을 직접 읽는다.** 저장소마다 형식이 다르고 바뀌므로, 읽는 규칙이 추정이 되고 오래 맞출 수 없다.
- **양방향으로 맞춘다.** Multica CLI의 쓰기에는 조건부 갱신이 없어 동시에 고친 것을 가릴 수 없고, 저장소의 검사를 거치지 않은 변경이
  git에 들어온다.
- **지금처럼 진행 중인 일만 보인다.** 남은 일과 시작 전 의견의 자리가 계속 없다.

## What would reopen it

- 보드에서 고친 것을 git으로 가져와야 할 만큼, 사람들이 로드맵을 보드에서 고치려 할 때.
- 항목의 수가 많아 보드가 읽히지 않을 때.
- Multica가 바깥 원본과 이슈를 맞추는 기능을 스스로 갖출 때.
