# Steprail

Steprail은 코딩 에이전트가 저장소에 남기는 변경을 믿을 수 있게 만든다. 사람은 자기 checkout에서 연 Claude Code나 Codex 세션으로 일하고,
팀은 그 일을 Multica 이슈에서 함께 본다. Steprail은 둘 사이에서 세션의 일을 이슈에 기록한다.

## 하는 일

- **단계 도구**(`steprail mcp`): 에이전트 CLI가 띄우는 MCP 서버다. 세션을 이슈에 잇고, 플랜을 이슈에 올린다. 단계마다 저장소의 검사를 돌려
  통과한 변경만 커밋해 push하고, 이슈에 단계 보고를 남긴다. 일이 끝나면 저장소의 명령으로 풀 리퀘스트를 열고 검토 요약을 남긴다.
- **checkout과 사람을 가로지르는 일**: 같은 저장소에서 끝나지 않은 다른 이슈와 겹치는 경로, push 전 작업의 게시와 범위 알림, 다른 이슈에
  묻는 문의, 세션이 아직 읽지 않은 이슈의 새 댓글.
- **git을 따르는 보드**: 저장소의 로드맵 항목을 시작 전 이슈로 보드에 둔다(`steprail roadmap`). 커밋을 자기 도구로 하는 저장소의 이슈는
  작업 동사로 단계를 옮기거나(`steprail work`), 저장소가 브랜치마다 낸 사실대로 맞춘다(`steprail branches`).
- **래퍼**(`steprail-claude`, `steprail-codex`): 사람 없이 Multica 에이전트에게 맡긴 이슈를 샌드박스 안의 에이전트 CLI로 돌린다.

하지 않는 일도 정해져 있다. 이슈, 배정, 받은편지함, 알림은 Multica가 맡는다. 검사, 합치기, 리뷰 절차, 커밋 규약은 저장소의 것이고,
Steprail은 저장소 계약 `steprail.toml`이 선언한 명령을 부를 뿐이다. 풀 리퀘스트를 병합하지 않는다.

## 맞는 저장소

- 팀이 Multica 워크스페이스에서 이슈로 일을 나누고, 에이전트 세션이 그 일을 하는 저장소. Multica 없이는 쓰지 못한다.
- 플랜, 승인, 작업 기록을 따로 두지 않은 저장소는 Steprail의 것을 그대로 쓴다. 이슈 댓글의 플랜 리비전, 이슈를 backlog에서 꺼내는 승인,
  단계 보고, 검토 요약이다.
- 자기 하네스로 플랜, 승인, 검토를 기록하는 저장소는 그것을 그대로 둔다. 무거운 검사는 풀 리퀘스트 때로 미루고, 자기 풀 리퀘스트 명령과
  커밋 트레일러를 저장소 계약으로 넘긴다. 그런 저장소가 Steprail에서 얻는 것은 clone과 사람을 넘는 일이다. 이 경계는
  [결정 기록](docs/decisions/steprail-owns-what-crosses-checkouts-people-and-repositories-and-replaces-no-repository-engineering.md)이 정한다.
- 커밋과 풀 리퀘스트까지 자기 도구로 만드는 저장소는 단계 도구 가운데 커밋하지 않는 것만 등록하고(`steprail mcp --without-steps`),
  보드는 작업 동사나 브랜치 사실로, push 전의 작업은 `steprail publish`로 나눈다. 그 길은
  [안내서](docs/guides/local-sessions.md#저장소의-도구가-커밋하는-흐름)에 있다.

## 필요한 것

- Multica 워크스페이스의 member 계정, 이슈를 올릴 프로젝트, 그 계정으로 로그인한 `multica` CLI.
- git, 그리고 Claude Code나 Codex.

## 시작하기

1. 릴리스의 바이너리를 설치한다. mise를 쓰면 `steprail`, `steprail-claude`, `steprail-codex`, `steprail-smoke`가 PATH에 놓인다.
   직접 내려받기와 소스 빌드는 [설치](docs/guides/local-sessions.md#설치)에 있다.

   ```bash
   mise use -g github:junyeong-ai/steprail
   ```

2. 일할 저장소에 단계 도구를 등록한다: [저장소에 등록하기](docs/guides/local-sessions.md#저장소에-등록하기).
3. Steprail을 들이는 일 자체를 이슈 하나로 한다. 에이전트가 저장소의 검사를 읽어 `steprail.toml`을 쓰고, 팀의 리뷰를 거쳐 들어간다:
   [저장소에 들이기](docs/guides/repository-contract.md#저장소에-들이기).
4. 그 뒤의 일은 세션에 말로 맡긴다: [일하는 흐름](docs/guides/local-sessions.md#일하는-흐름).

사람 없이 맡기려면 [multica-runs.md](docs/guides/multica-runs.md), 워크스페이스에서 걸린 일을 한눈에 보려면
[work-in-flight.md](docs/guides/work-in-flight.md), Multica 배포를 올린 뒤에는 [smoke-test.md](docs/guides/smoke-test.md)를 본다.

## 문서

| 알고 싶은 것 | 있는 곳 |
| --- | --- |
| 설치하고 쓰는 법 | [docs/guides/](docs/guides/) |
| 왜 이렇게 정했는가 | [docs/decisions/](docs/decisions/) |
| 설계가 무엇을 따졌는가 | [docs/design/](docs/design/) |
| Multica와 에이전트 CLI에서 확인한 것 | [docs/premises.md](docs/premises.md) |
| 낱말의 뜻 | [docs/glossary.md](docs/glossary.md) |
| 부분과 구조 | [docs/architecture.md](docs/architecture.md) |

이 저장소를 고치는 에이전트의 지침은 [AGENTS.md](AGENTS.md)에 있다. 처음 clone하면 `mise run setup`으로 git 훅을 켜고, 커밋 전에는
`mise run check:fast`, push 전에는 `mise run check`를 돌린다.
