# 여러 세션을 나란히 돌리기

상태: 구현, 2026-12-04. 18번 마일스톤이다. 착지한 뒤로 고치지 않는 기록이다. 지금 동작은 [architecture.md](../architecture.md)의 지도가 가리키는 코드가, 쓰는 법은
[guides/local-sessions.md](../guides/local-sessions.md)가 말한다. 근거는
[steprail-collects-no-usage-and-leaves-it-to-multica-and-the-agent-clis.md](../decisions/steprail-collects-no-usage-and-leaves-it-to-multica-and-the-agent-clis.md)와
[people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](../decisions/people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md)이고,
에이전트 CLI가 단계 도구에 주는 것은 premises.md의 [MCP 서버와 안내](../premises.md#mcp-서버와-안내)에 있다.

한 사람이 오케스트레이터 에이전트 하나로 로드맵을 조율하며, 터미널 멀티플렉서 같은 도구로 Claude Code와 Codex 작업 세션 여럿을 나란히 돌린다.
단계 도구는 자기가 시작된 폴더의 checkout 하나만 다루므로, 작업 세션마다 checkout과 CLI 프로세스를 따로 두면 지금도 돈다. 그러나 그 운영법이
어디에도 없고, worktree에서 확인한 적이 없다. 이슈에는 모든 단계가 그 사람의 이름으로만 남아, 어느 CLI의 어느 세션이 한 단계인지 알 수 없다.

## 장면

| 누가 | 하려는 것 | 받는 것 |
| --- | --- | --- |
| 오케스트레이터를 쓰는 사람 | 로드맵을 Multica에 세우고 작업 세션 여럿을 나란히 돌린다 | 안내서의 운영법. 작업 세션마다 worktree와 CLI 프로세스를 두고, 묻지 않고 단계 도구를 붙이는 실행 플래그로 띄운다 |
| 섞인 CLI를 지켜보는 팀원 | 어느 단계를 어느 CLI가 했는지 본다 | 단계 보고의 "에이전트 CLI: Codex 0.173.0" |
| 비용을 보는 사람 | 로컬 세션의 사용량을 이슈에 잇는다 | 단계 보고 표지의 세션 id. 팀의 관측 시스템에서 같은 `session_id`의 기록을 찾는다 |
| 서브에이전트를 쓰는 에이전트 | 같은 이슈의 일을 나눈다 | 부모 세션의 단계 도구가 한 단계로 커밋한다. 다른 이슈는 다른 작업 세션이 맡는다 |

## 정한 것

- **단계 보고가 그 단계를 마친 에이전트 CLI를 적는다.** `finish_step`을 부른 요청의 클라이언트 정보에서 이름, 사람이 읽는 이름(title),
  버전을 읽는다. 보고에는 "에이전트 CLI: Claude Code 2.1.336"처럼 적고, 표지에는 `agent_cli=claude-code agent_cli_version=2.1.336`을 붙인다.
  - 이름과 버전이 글자, 숫자, `.`, `-`, `_`, `+`만으로 된 64자 이하일 때만 적는다. 사람이 읽는 이름이 그 밖의 글자를 담으면 이름을 쓴다.
    클라이언트 정보가 없거나 이 규칙에 맞지 않으면 보고에 "에이전트 CLI: 알리지 않음"이라고 적고, 표지에는 필드를 두지 않는다.
- **세션 id는 에이전트 CLI가 알려 줄 때만 적는다.** Claude Code는 단계 도구의 환경에 `CLAUDE_CODE_SESSION_ID`로 그 세션의 id를 주고, 이 id는
  Claude Code가 OpenTelemetry로 내보내는 `session_id`와 같다. 단계 도구는 시작할 때 그 값을 읽고, `finish_step`을 부른 클라이언트가 Claude
  Code일 때만 표지에 `session=<id>`로 적는다. 다른 클라이언트가 조상 프로세스에게서 물려받은 값을 그 클라이언트의 세션으로 적지 않기 위해서다.
  Codex는 세션 id를 주지 않으므로 적지 않는다.
- **두 길에서 같다.** 맡긴 실행에서도 단계 도구는 같은 규칙으로 적는다.
- **오케스트레이터를 위한 도구를 따로 두지 않는다.** 로드맵은 Multica CLI(`multica issue create --parent --stage --blocked-by`)로 만들고, 진행은
  `list_work_in_flight`를 `scope: workspace`로 불러 본다. `create_issue`는 부른 세션을 그 이슈로 옮기므로 작업 세션에서만 쓴다.
- **안내서가 여러 세션을 나란히 돌리는 법을 보인다.**
  - 작업 세션 하나에 이슈 하나, worktree 하나, CLI 프로세스 하나를 둔다. 같은 checkout에서 두 세션이 일하면 한 단계에 두 일이 섞인다.
  - Codex의 신뢰와 Claude Code의 서버 승인은 폴더마다 따로일 수 있으므로, 단계 도구를 실행 플래그로 붙여 띄운다. Claude Code는 `--mcp-config .mcp.json`, Codex는
    `-c mcp_servers.steprail.…`이다.
  - 작업 세션에 바로 말하려면 그 창에 쓰고, 팀이 볼 기록으로 남기려면 이슈 댓글로 쓴다. 댓글은 다음 단계 경계에 닿는다.
  - 작업 세션이 올린 플랜은 그 사람이 올린 것이므로, 승인은 다른 member가 한다. 그 사람의 로그인으로 도는 오케스트레이터는 맡긴 실행의
    플랜을 그 사람의 권한으로 승인할 수 있다.
  - 서브에이전트는 같은 이슈 안에서만 쓴다. 서브에이전트는 부모 세션의 MCP 서버를 함께 쓰는 것으로 보인다. 그렇다면 worktree에서 다른
    이슈를 맡긴 서브에이전트의 단계는 부모의 checkout에서 커밋된다.

## 버린 것

| 길 | 버린 이유 |
| --- | --- |
| 단계 도구가 부르는 쪽의 폴더를 인자로 받아 그 checkout을 다루기 | 도구마다 경로 인자가 붙고, 잘못 준 경로로 다른 이슈에 커밋할 수 있다. 작업 세션을 따로 띄우면 같은 일을 구조로 한다 |
| 트레일러에 에이전트 CLI와 세션을 적기 | 공개 계약이 바뀐다. 누가 한 단계인지는 이슈의 단계 보고로 충분하다 |
| 오케스트레이터용 이슈 만들기 도구 | Multica CLI의 사본이다 |
| 터미널 멀티플렉서를 Steprail이 다루기 | 특정 도구에 묶인다. 실행 플래그만 보이면 어느 도구에서도 쓴다 |
| 단계 보고에 사용량을 싣기 | 사용량은 모으지 않고 잇는 열쇠만 남긴다는 결정이 있다 |

## 결정과 계약에서 바뀌는 것

- 사용량에 관한 결정 기록이 이 설계를 근거로 둔다. 공개 계약은 바뀌지 않는다. 단계 보고의 표지는 Steprail만 읽는 형식이고, 더한 필드는
  읽던 필드를 바꾸지 않는다.
- 용어집의 단계 보고 행과 architecture.md의 단계 도구 설명, 안내서 local-sessions.md가 바뀐다.

## 판정 지표

- 단계 보고 가운데 에이전트 CLI가 적힌 비율과, Claude Code 단계 가운데 세션 id가 적힌 비율.
- 작업 세션이 checkout을 나눠 써서 한 단계에 두 이슈의 변경이 섞인 일.

## 확인한 것

dev 배포의 시험 이슈 둘에서, 한 저장소의 worktree 둘에 Claude Code와 Codex 작업 세션을 안내서의 실행 플래그로 하나씩 띄웠다. 두 세션 모두
detached HEAD에서 이슈 브랜치로 옮겨 단계를 마쳤고, 단계 보고가 각자의 에이전트 CLI를 적었다. Claude Code 단계의 표지에는 그 세션의 id가
붙었고, Codex 단계에는 없었다. 나중에 마친 단계는 먼저 push된 이슈와 함께 바꾼 경로를 보고했다(premises.md의 [로컬 세션](../premises.md#로컬-세션)). 세션 id가
텔레메트리의 `session_id`와 같은 것은 이 기계의 대화형 세션으로 확인했다([MCP 서버와 안내](../premises.md#mcp-서버와-안내)). 터미널 멀티플렉서로 띄운 창과, 서브에이전트가 부모 세션의 단계 도구를
함께 쓰는지는 확인하지 않았다.
