---
id: steprail-decision-steprail-is-a-standalone-project-that-harness-tools-integrate-with-one-way
title: Steprail is a standalone project that harness tools integrate with one way
status: accepted
created: 2026-11-29
---

# Steprail은 단독 프로젝트이고, 하네스 도구는 한 방향으로만 잇는다

## Context

메인테이너가 2026-11-29에 정했다. 같은 날
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](steprail-runs-on-multica-through-the-surfaces-it-promises.md)로 Multica 위에서
도는 래퍼와 단계 도구를 설계하기로 한 뒤, 메인테이너는 이 도구가 다루는 영역에 맞는 이름을 제안하게 했다. 그리고 이 도구를 단독
프로젝트로 둘지, 저장소의 하네스를 만드는 도구에 기능으로 넣을지도 검토하게 했다.

세션은 실제 사용 시나리오를 따라 이 도구의 영역을 정했다. 그 영역은 "에이전트가 저장소에 남기는 변경을 믿을 수 있게 만드는 일"이고,
다섯 가지로 나뉜다.

- 가두기: 샌드박스
- 따르기: 저장소 계약
- 남기기: 증거와 출처
- 막기: 사람의 승인
- 알리기: 겹침 신호

처음에는 가두기에 예산도 들었다. 같은 날 메인테이너는 예산을 만들지 않고, 실행의 한도는 Multica 에이전트의 설정대로 에이전트 CLI가 걸게
하기로 정했다([steprail-builds-no-budget-and-run-limits-stay-with-the-agent-cli-as-the-multica-agent-sets-them.md](steprail-builds-no-budget-and-run-limits-stay-with-the-agent-cli-as-the-multica-agent-sets-them.md)).
그래서 가두기에서 예산을 뺐다.

이름 후보는 2026-11-29에 crates.io, npm, GitHub에서 조회했다. `jig`, `plumb`, `warden`, `vouch`, `ratchet`, `tether`, `gantry` 같은 짧은
낱말은 crates.io에 이미 있었다.

하네스 도구는 Claude Code의 하네스(규칙, 훅, 설정, 스킬)를 만들고 오프라인에서 결정적으로 검증한다. 네트워크에 기대지 않고, 작업 흐름을
조율하지 않으며, 저장소마다 바이너리의 버전을 고정한다. 이 도구는 그와 달리 Multica와 통신하고, git에 push하고, Codex까지 샌드박스에
넣는 실행 시점의 감독자다.

세션이 물은 질문과, 메인테이너가 고른 답은 다음과 같다.

- 질문: "새 구조의 도구 이름을 무엇으로 할까? 영역은 '에이전트가 저장소에 남기는 변경을 믿을 수 있게 만드는 일'(가두기, 따르기,
  남기기, 막기, 알리기)이다. 이름은 새 구조의 첫 커밋에서 크레이트·바이너리·저장소 계약 파일·환경 변수·트레일러에 한 번에
  적용한다."
- 보인 답: "Railproof (권장)", "Steprail", "Jigline"
- 고른 답: "Steprail"

이어서 세션은 Steprail을 단독 프로젝트로 두고 하네스 도구와는 한 방향으로만 잇는 길(권장), 하네스 도구에 기능으로 넣는 길, 하네스 도구의
저장소 안에 별도 바이너리로 두는 길을 보였다. 메인테이너는 첫 번째를 골랐다. 그리고 이 저장소가 Multica 밖의 어떤 저장소에도 기대거나
묶이지 않고, 어느 조직의 도메인도 담지 않게 했다.

## Decision

1. **이름은 Steprail이다.** crate는 `steprail-<part>`, 명령은 `steprail`과 래퍼 `steprail-claude`·`steprail-codex`, 저장소 계약은
   `steprail.toml`, 환경 변수는 `STEPRAIL_*`, 커밋 트레일러는 `Steprail-*`다. 형식은 `.claude/rules/naming.md`가 정한다.
2. **Steprail은 단독 프로젝트다.** 이 저장소의 코드, 주석, 문서, 커밋은 다른 저장소의 이름, 경로, 식별자를 쓰지 않고, 조직의 도메인과
   주소도 쓰지 않는다. 이름을 쓰는 것은 Steprail이 그 위에서 도는 Multica와 에이전트 CLI뿐이다.
3. **하네스 도구와는 한 방향으로만 잇는다.**
   - Steprail은 저장소 계약의 스키마와 트레일러의 형식을 공개 계약으로 낸다.
   - 하네스 도구는 그 계약으로 `steprail.toml`을 만들고 검사하며, 커밋 메시지 검사에서 Steprail의 트레일러를 받아들인다.
   - Steprail은 어떤 하네스 도구도 알지 않는다.

## Consequences

- Multica를 쓰는 팀은 Steprail만 설치하면 된다. 하네스 도구를 쓰는 저장소에서는 두 도구가 공개 계약으로만 만난다.
- Multica의 변화에 맞춘 Steprail의 릴리스가 하네스 도구의 릴리스와 저장소별 버전 고정을 움직이지 않는다. 하네스 도구는 오프라인·결정적인
  성격을 지킨다.
- 공개 계약은 버전을 매겨 낸다. 그 형식을 바꾸면 하네스 도구가 따라 바뀌어야 하기 때문이다.
- Steprail과 하네스 도구는 릴리스를 따로 한다. 두 도구가 함께 쓸 코드는 설정 읽기와 JSON 출력 정도라, 합쳐도 줄어드는 일이 크지 않다.

## Alternatives

- **하네스 도구에 기능으로 통합한다.** 도구와 설정 파일이 하나가 된다. 그러나 오프라인 도구에 네트워크, Multica, Codex 샌드박스가
  들어가고, Steprail을 쓰지 않는 사용자까지 그 의존성과 공격 면을 떠안는다. Multica의 변화가 하네스 도구를 쓰는 모든 저장소의 버전
  고정을 옮기게 한다.
- **하네스 도구의 저장소 안에 별도 바이너리로 둔다.** 저장소와 CI를 함께 쓴다. 그러나 릴리스 주기가 묶이고 두 제품의 경계가 흐려진다.
- **Railproof.** 가두기, 막기, 남기기를 함께 담는다. 메인테이너는 Steprail을 골랐다.
- **Jigline.** 저장소 계약의 뜻에 가깝지만 비유가 낯설다.

## What would reopen it

- 하네스 도구가 실행 시점의 감독이나 Multica 연동을 자기 영역으로 받아들일 때.
- 두 도구를 함께 쓰는 저장소에서 공개 계약만으로는 맞지 않는 연동이 거듭 필요할 때.
