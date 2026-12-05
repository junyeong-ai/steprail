---
id: steprail-decision-steprail-builds-no-budget-and-run-limits-stay-with-the-agent-cli-as-the-multica-agent-sets-them
title: Steprail builds no budget, and run limits stay with the agent CLI as the Multica agent sets them
status: accepted
created: 2026-11-29
---

# Steprail은 예산을 만들지 않고, 실행의 한도는 Multica 에이전트가 정한 대로 에이전트 CLI가 건다

## Context

메인테이너가 2026-11-29에 정했다. 구현 계획의 9번 마일스톤인 예산은 "Multica의 실행별 비용과 Claude Code의 `--max-budget-usd`로 무엇이 되는지
확인한 뒤, 누가 예산을 정할지(저장소 계약인지 데몬 소유자인지)를 정한다"였다. 세션은 Multica 저장소의 커밋 `ad746a6`과 이 기계의 Claude
Code, codex-cli 0.172.0에서 다음을 확인했다(premises.md의 [사용량과 한도](../premises.md#사용량과-한도)와 [예산, 훅, 텔레메트리](../premises.md#예산-훅-텔레메트리)).

- Multica는 실행마다 사용량을 기록하지만 한도를 강제하지 않는다. 비용은 제공자가 직접 알려 줄 때만 남는다. Claude와 Codex 실행은 토큰
  수만 남는다.
- Claude Code의 `--max-budget-usd`는 `--print`에서 실행의 한도가 된다. Claude 래퍼는 에이전트 설정에서 온 이 인자를 그대로 넘긴다.
- Codex의 예산 기능(`rollout_budget`, `token_budget`)은 개발 중이고 기본으로 꺼져 있다.

세션이 물은 질문과 보인 답, 메인테이너가 고른 답은 다음과 같다.

- 질문: "Steprail의 9번 마일스톤인 예산을 어떻게 할까? 확인한 사실은 다음과 같다. ① Multica는 실행마다 사용량을 기록하지만 한도는
  강제하지 않는다. Claude와 Codex 실행은 토큰 수만 남고 비용(달러)은 비어 있다. ② Claude Code의 실행별 한도 `--max-budget-usd`는 Multica
  에이전트 설정의 인자로 줄 수 있고, Steprail의 Claude 래퍼가 이미 그대로 넘긴다. ③ Codex 0.172.0의 예산 기능(`rollout_budget`,
  `token_budget`)은 아직 개발 중이라 기본으로 꺼져 있다. 비용은 실행이 도는 기계의 데몬 소유자가 쓰는 구독에서 나간다."
- 보인 답: "지금은 만들지 않는다 (권장)", "이슈별 누적 토큰 한도", "저장소 계약에 예산", "데몬 소유자가 환경 변수로"
- 고른 답: "지금은 만들지 않는다 (권장)"

## Decision

1. **Steprail은 예산을 만들지 않는다.** 저장소 계약에도, 래퍼에도 예산 설정을 두지 않는다.
2. **실행의 한도는 에이전트 CLI가 건다.** 한도는 Multica 에이전트 설정의 인자로 준다. Claude Code의 `--max-budget-usd`가 그것이고, 래퍼는
   그 인자를 넘긴다.

## Consequences

- 실행별 한도는 Multica에서 에이전트를 설정하는 사람이 정한다. 팀은 그 값을 Multica 화면에서 본다.
- Codex 실행에는 지금 걸 수 있는 한도가 없다.
- 한 이슈에서 실행이 거듭될 때의 누적 비용은 막지 않는다. `multica issue usage`와 Multica의 사용량 화면으로 본다.

## Alternatives

- **이슈별 누적 토큰 한도.** 래퍼가 실행 전에 `multica issue usage`로 합계를 읽고 넘으면 거절한다. 거듭되는 실행은 막지만 토큰은
  모델마다 값이 달라, 비용의 한도가 되지 못한다.
- **저장소 계약의 `[budget]`.** 공개 계약이 늘고, 구독 비용을 내는 데몬 소유자가 아니라 저장소 관리자가 정하게 된다.
- **데몬 소유자의 환경 변수.** 비용을 내는 사람이 정하지만, 팀이 Multica에서 볼 수 없고 기계마다 따로 설정해야 한다.

## What would reopen it

- Codex의 예산 기능이 안정된다. 그러면 래퍼가 그 설정을 받는 인자에 넣을지 따진다.
- Multica가 Claude나 Codex 실행의 비용을 기록하거나, 스스로 한도를 두게 된다.
- 한 이슈의 실행이 거듭되어 비용이 문제가 된 일이 생긴다.
