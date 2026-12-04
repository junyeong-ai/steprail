# Steprail 구현 계획

상태: 계획, 2026-12-03. 범위는
[steprail-runs-on-multica-through-the-surfaces-it-promises.md](../decisions/steprail-runs-on-multica-through-the-surfaces-it-promises.md)가,
지금 있는 것은 [architecture.md](../architecture.md)가 말한다.

이 목록에는 끝나지 않은 마일스톤만 있다. 끝난 마일스톤이 만든 것은 architecture.md가, 그 마일스톤이 따진 것은 그 마일스톤의 설계 기록이
말한다. 번호는 마일스톤의 이름이므로, 끝난 마일스톤이 빠져도 바뀌지 않는다. 목록의 순서가 만드는 순서다.

## 구성

지금 있는 crate는 [architecture.md](../architecture.md)가 말한다. 의존성은 처음 더하는 날의 레지스트리 버전으로 더한다
(`.claude/rules/rust.md`).

## 검증 방식

- `mise run check`는 에이전트 CLI, 네트워크, Multica 없이 도는 테스트만 돌린다. 파싱, 설정 합치기, 승인 판정처럼 입력과 출력으로 정해지는
  일을 시험한다. 가드의 시험은 거부되는 입력을 넣고 그 거부를 확인한다.
- 마일스톤이 끝나면 실제 Multica에서 확인한다. 팀이 운영하는 Multica 배포나 자체 호스팅으로 띄운 Multica의 워크스페이스에 커스텀 런타임
  프로필을 등록하고, 그 런타임의 에이전트에게 이슈를 맡긴다. 데몬의 작업 폴더 루트는 Claude Code 세션의 scratchpad 밖에 둔다. 그
  아래에서는 저장소의 하네스가 실리지 않는다. `multica repo add`가 `file://`을 거부하므로 시험 저장소는 http(s)나 ssh로 내놓는다. 찾은 것은
  [premises.md](../premises.md)에 남기고, 확인에 쓴 런타임, 에이전트, 저장소는 확인이 끝나면 지운다.
- 따질 것이 있는 마일스톤은 시작할 때 `docs/design/`에 설계 기록을 쓰고, 그 기록이 이 계획의 해당 항목을 대신한다.

## 마일스톤

10~13번은 끝난 9번과 함께 하나를 겨냥한다. 여러 저장소의 작업이 한 Multica 워크스페이스에 모일 때, 사람이 Multica만 보고도 전체 작업과
그 진행, 충돌과 중복을 이해하게 하는 것이다. 화면은 Multica의 이슈, 문서, 댓글이고, Steprail은 따로 페이지를 띄우거나 플러그인을 만들지 않는다.
Steprail이 보이는 것은 사실이다. 경로의 겹침, 차단 관계, 검사 결과, 풀 리퀘스트가 그렇다. 중복이나 충돌이라는 판단은 에이전트가 플랜
리비전에 적고 사람이 정한다. 마일스톤마다 설계 기록이 판정 지표를 둔다.

### 10. 읽히는 이슈 보고

Steprail이 이슈에 다는 모든 댓글이 같은 틀을 따른다. 첫 줄은 알림에 그대로 보이는 평문이고, 사람이 할 일이 그 아래에 온다. 풀 리퀘스트를
열 때는 검토 요약을 남긴다. 설계는 [readable-issue-reports.md](readable-issue-reports.md)다.

### 11. 저장소를 넘는 관계와 중복

에이전트가 플랜을 세울 때 받는 진행 중인 작업에, 이 이슈와 차단 관계로 이어진 다른 프로젝트의 이슈를 더한다. 그리고 중복을 플랜
리비전의 관계로 적어 원본 이슈에 알리고, 닫는 일은 사람이 Multica의 중복 표시로 한다. 설계는
[related-work-across-projects.md](related-work-across-projects.md)다.

### 12. 기준 브랜치

프로젝트가 기본 브랜치가 아닌 브랜치를 고정하면, 기준 커밋, 저장소 계약, 겹침, 풀 리퀘스트의 대상이 모두 그 브랜치를 따른다. 설계는
[base-branch.md](base-branch.md)다.

### 13. git에 남는 승인

단계 커밋이 Multica 없이도 읽히는 기록을 지닌다. 이슈 키, 플랜 리비전의 번호, 승인한 사람과 승인한 때다. 손으로 만든
커밋도 같은 트레일러를 달 수 있으므로, 승인한 타임라인 활동의 id도 남겨 Multica가 있는 동안은 대조할 수 있게 한다. 플랜 본문은 git에
두지 않는다. 설계는 [approval-in-git.md](approval-in-git.md)다.

14, 15번은 저장소와 에이전트 CLI가 Steprail을 들이는 길을 넓힌다. 에이전트가 Steprail에 대해 알아야 할 것은 단계 도구가 MCP로 준다.
바이너리와 함께 나가므로 도구의 버전과 어긋나지 않는다.

### 14. 저장소 도입

에이전트가 저장소 계약을 바르게 쓰고, 읽히지 않는 계약이 기준 브랜치에 들어가지 않게 한다. 단계 도구가 `steprail.toml`과 사진 목록의
형식을 MCP 리소스로 준다. 단계 커밋과 풀 리퀘스트 전에는 커밋하거나 넘길 계약을 읽어 보고, 읽히지 않으면 거절한다. 안내서는 도입
자체를 Steprail 이슈 하나로 하는 흐름을 보인다. 설계는 [repository-adoption.md](repository-adoption.md)다.

### 15. Codex 로컬 세션

사람이 Codex로도 로컬 세션을 연다. 저장소가 단계 도구를 Codex에도 등록하고, Codex는 instructions의 첫 줄만 먼저 보이므로 그 줄만으로
흐름의 첫 규칙이 읽히게 한다. 먼저 저장소의 `.codex/config.toml`로 단계 도구를 그 저장소에만 붙일 수 있는지 확인한다. 붙일 수 없으면
사용자 설정에 등록한 단계 도구가 모든 저장소에 붙으므로, 이 마일스톤을 다시 정한다. 로컬 세션을 Claude Code로 정한 결정 기록이 바뀐다.
