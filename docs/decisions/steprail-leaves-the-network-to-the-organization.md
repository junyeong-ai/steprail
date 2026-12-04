---
id: steprail-decision-steprail-leaves-the-network-to-the-organization
title: Steprail leaves the network to the organization
status: accepted
created: 2026-11-29
---

# 네트워크는 조직이 정한다

## Context

메인테이너가 2026-11-29에 정했다. 세션이 forge에 닿는 네트워크 경로를 조직의 프록시와 고정 출구 IP 가운데 어느 쪽으로 안내할지 묻자,
메인테이너는 이렇게 답했다.

> 프록시까지 우리가 다뤄야돼? 그건 조직의 상황으로 알아서 설계하면 되는거 아니야?
> 이것까지 의존성이 있는거야?

세션은 구성 요소가 표준 프록시 변수를 따를 뿐이고, 그 값과 forge의 허용 목록을 통과하는 길은 조직의 네트워크가 정한다고 정리했다.
Steprail에는 서버와 이미지가 없고, 데몬이 도는 기계와 사람이 로컬 세션을 여는 기계에서 돈다.

이 기록은 처음에 Steprail을 소스로만 내고 이 저장소에 배포처를 두지 않는다는 결정도 담았다.
[steprail-ships-apache-2-0-binaries-that-ci-builds-from-version-tags.md](steprail-ships-apache-2-0-binaries-that-ci-builds-from-version-tags.md)가
2026-12-05에 그것을 버전 태그의 릴리스 바이너리로 바꾸었다.

## Decision

1. **Steprail은 조직의 네트워크 경로를 정하지 않는다.** 래퍼와 단계 도구, 그리고 그것들이 부르는 git, 에이전트 CLI, `multica` CLI는 표준
   프록시 변수를 따른다. 그 값은 데몬을 띄우는 사람이 데몬의 환경으로, 로컬 세션을 여는 사람이 자기 셸의 환경으로 준다.
2. **조직의 네트워크를 적지 않는다.** 이 저장소의 코드와 문서에는 조직의 프록시, 출구 IP, 허용 목록을 적지 않는다.

## Consequences

- 조직의 프록시, 출구 IP, 허용 목록은 조직이 정하고, 데몬과 로컬 세션의 환경으로 들어온다.

## Alternatives

- **조직의 프록시나 고정 출구 IP를 기준으로 안내한다.** 조직마다 다른 네트워크를 Steprail이 하나로 정하게 된다.
