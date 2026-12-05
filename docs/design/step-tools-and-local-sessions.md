# 단계 도구와 로컬 세션

상태: 구현, 2026-11-29. 3번 마일스톤이다. 착지한 뒤로 고치지 않는 기록이다. 지금 동작은 [architecture.md](../architecture.md)의 지도가 가리키는 코드가 말한다. 근거는
[people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](../decisions/people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md),
[agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md](../decisions/agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md),
[steprail-leaves-the-network-to-the-organization.md](../decisions/steprail-leaves-the-network-to-the-organization.md)다.

이 마일스톤으로, 사람이 자기 checkout의 루트에서 연 Claude Code 세션이 Multica 이슈를 만들거나 이어받는다. 단계마다 검사를 지난 커밋이
트레일러를 달고 push되고, 이슈에 단계 보고가 남는다. 다른 PC에서는 그 이슈에서 지켜본다. 플랜 리비전과 승인은 5번, PR은 6번에서 더한다.

## 세션이 단계 도구를 얻는 길

저장소가 `.mcp.json`에 `steprail mcp`를 등록해 두면, 그 저장소에서 연 세션마다 단계 도구가 붙는다. Claude Code는 `.mcp.json`의 서버를 사람이
한 번 승인한 뒤에 잇는다(2.1.332의 `claude mcp --help`). 저장소가 등록하지 않았으면 사람이 `claude mcp add`로 등록한다. Multica 실행에서는
래퍼가 `--mcp-config`로 등록한다(2번).

로컬 세션에는 Steprail이 샌드박스를 걸지 않는다. 사람이 곁에 있고, 샌드박스를 켤지는 저장소의 Claude 설정이 정한다. 그래서 로컬 세션에서는
에이전트가 직접 커밋할 수 있다. 단계 도구는 그런 커밋을 막지 않고 단계 보고에 드러낸다. 2026-11-29 메인테이너가 정했다.

- 질문: "사람이 자기 checkout에서 연 로컬 Claude Code 세션에 Steprail이 샌드박스를 걸까? Multica 실행(사람 없이 맡긴 일)에는 샌드박스를
  건다. 그래서 에이전트는 파일만 고치고, 커밋과 push는 단계 도구만 한다. 로컬 세션에는 사람이 곁에 있고, 이전에 '로컬에서는 바이패스모드로
  사용하는게 친숙하고'라고 했던 자리다. 저장소는 자기 `.claude/settings.json`으로 샌드박스를 켤 수 있다. 다만 [앞서 실행으로] 확인한 바로는,
  프로젝트 설정에 둔 신원 가리기(`sandbox.credentials`)는 적용되지 않는다."
- 보인 답: "걸지 않는다, 밖의 커밋은 알린다 (권장)", "Steprail 실행 명령으로 건다"
- 고른 답: "걸지 않는다, 밖의 커밋은 알린다 (권장)"

## 도구

| 도구 | 입력 | 하는 일 |
| --- | --- | --- |
| `create_issue` | 제목, 설명, Multica 프로젝트 | 세션에서 다듬은 요구사항으로 이슈를 만들고 세션을 그 이슈에 잇는다 |
| `open_issue` | 이슈 키, 생략하면 지금 이어진 이슈 | 이슈의 제목, 설명, status, 최근 댓글을 돌려주고 세션을 그 이슈에 잇는다 |
| `finish_step` | 단계의 제목과 요약 | 검사를 돌리고, 지나면 트레일러를 단 커밋을 만들어 push하고, 이슈에 단계 보고를 남긴다 |

에이전트는 MCP 서버의 `instructions`와 도구 설명으로 순서를 받는다. 먼저 이슈에 잇고, 파일을 고치고, 단계의 끝마다 `finish_step`을 부르고,
스스로 커밋하지 않는다는 것이다. Multica 실행에서는 실행의 이슈에 이미 이어져 있으므로, `create_issue`는 거절하고 `open_issue`는 그 이슈만
돌려준다.

## 장면

| 장면 | 단계 도구가 하는 일 |
| --- | --- |
| 세션에서 요구사항을 다듬고 이슈로 올린다 | `create_issue`로 이슈를 만들고, 브랜치 `steprail/<이슈 키>`를 지금의 HEAD에서 만들어 옮긴다. 커밋하지 않은 변경은 그대로 따라온다 |
| 이슈를 올릴 Multica 프로젝트가 정해지지 않았다 | 저장소 URL로 짐작하지 않는다. 도구 설명이 에이전트에게 사람에게 묻거나 `multica project list`로 고르게 한다 |
| 남이 쓴 이슈를 이어받는다 | `open_issue`로 이슈를 읽고, 그 이슈의 브랜치가 있으면 옮기고 없으면 만든다 |
| 다음 날 같은 브랜치에서 세션을 다시 연다 | 브랜치 이름이 `steprail/<이슈 키>`이므로 그 이슈에 이어진 채로 시작한다. 로컬에 따로 남기는 상태는 없다 |
| 단계를 마친다 | 기준 커밋의 저장소 계약에서 검사를 읽어 차례로 돌린다. 모두 지나면 커밋하고, 브랜치를 push하고, 단계 보고를 남긴다 |
| 검사가 실패한다 | 커밋하지 않는다. 실패한 검사와 그 출력을 에이전트에게 돌려준다. 출력은 비밀을 담을 수 있으므로 이슈에 올리지 않는다 |
| 저장소의 git 훅이 커밋을 거부한다 | 검사가 실패한 것과 같이 다룬다. 훅은 저장소의 하네스이고, 단계 도구는 그것을 건너뛰지 않는다 |
| 바뀐 파일이 없다 | 커밋하지 않고 그 사실을 에이전트에게 돌려준다 |
| 지난 단계 커밋 뒤에 트레일러 없는 커밋이 있다 | 막지 않고 단계 보고에 그 커밋들을 적는다 |
| push가 실패한다(권한, 브랜치 보호, 다른 사람이 같은 브랜치에 먼저 push) | 커밋은 남긴다. 단계 보고에 push가 되지 않았다고 적고, 에이전트에게 이유를 돌려준다 |
| 이슈에 잇지 않고 단계를 마치려 한다 | 거절하고 먼저 이슈에 이으라고 돌려준다 |
| 기준 커밋을 정할 수 없다(`origin/HEAD`가 없다) | 거절하고 `git remote set-head origin --auto`를 알려 준다 |
| `steprail.toml`이 잘못됐다 | 거절하고 오류를 위치와 함께 돌려준다. 없는 것은 검사가 없는 계약으로 본다 |

## 정한 것

- **세션과 이슈를 잇는 것은 브랜치 이름이다.** 로컬 세션의 브랜치는 `steprail/<이슈 키>`다. Multica는 브랜치나 PR 제목에 이슈 키가 있으면 PR을
  이슈에 잇는다. Multica 실행은 실행 문맥으로 이슈에 잇고, 래퍼가 checkout을 같은 브랜치로 옮긴다
  ([plan-revisions-and-approvals.md](plan-revisions-and-approvals.md)).
- **기준 커밋**은 HEAD와 `refs/remotes/origin/HEAD`가 가리키는 기본 브랜치의 merge-base다. 저장소 계약은 그 커밋에서 읽는다.
- **트레일러**는 `Steprail-Issue: <이슈 id>`다. 사람이 읽는 키가 아니라 바뀌지 않는 id를 담는다. Multica 실행이면 `Steprail-Run: <실행 id>`를
  더한다. 형식은 공개 계약으로 `contracts/`에 낸다.
- **커밋의 작성자**는 그 checkout의 git 신원이다. 로컬 세션이면 그 사람, Multica 실행이면 데몬 소유자다.
- **Multica에 쓰는 신원**은 로컬 세션에서 그 사람의 `multica` CLI 로그인, Multica 실행에서는 실행 토큰이다. 단계 도구는 둘을 가르지 않고
  `multica` CLI를 부른다. CLI가 환경을 보고 신원을 고른다.
- **단계 보고**는 사람이 읽는 한국어 합니다체의 글이다. 기계가 읽는 부분은 두지 않는다. 그것을 읽을 플러그인을 만들지 않기로 했다
  ([steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md](../decisions/steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md)).
- **검사는 차례로 돌고 첫 실패에서 멈춘다.** 뒤의 검사는 대개 시험 묶음처럼 더 느리고, 앞의 실패를 고치기 전에는 알려 주는 것이 적다.
  에이전트는 실패한 검사의 출력 가운데 끝의 16KiB를 받는다. 실패는 대개 출력의 끝에 있고, 잘라 낸 양은 함께 알린다.
- **이어받을 브랜치는 원격에 직접 묻는다.** 다른 PC에서 push한 `steprail/<이슈 키>`가 있으면 받아서 그 브랜치를 잇는다. 마지막 fetch만 보면
  같은 이름의 새 브랜치를 만들어 원격과 갈라진다. 로컬 브랜치가 뒤처졌으면 원격의 것으로 fast-forward하고, 서로 갈라졌으면 옮기지 않고
  거절한다.
- **단계 도구는 상태를 따로 두지 않는다.** 이어진 이슈는 브랜치 이름에서, 지난 단계는 git log의 트레일러에서 읽는다. 그래서 세션이 끊기거나
  다른 PC에서 같은 브랜치를 이어도 어긋날 것이 없다.

## 계약에서 바뀌는 것 (v0)

- 저장소 계약에 `[[checks]]`를 더한다. 필드는 `name`, `run`, `timeout`이다. 실행이 끝날 때만 도는 검사(`when`)는 그것을 읽는 6번에서 더한다.
- 트레일러의 형식을 공개 계약으로 낸다(`contracts/steprail-trailers.v0.schema.json`).

## 확인한 것

실제 Multica와 Claude Code에서 확인한 것과 확인하지 않은 것은 premises.md의 [로컬 세션](../premises.md#로컬-세션)에 있다.
