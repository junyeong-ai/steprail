# Steprail 설계의 전제 확인

Steprail이 기대는 Multica, 에이전트 CLI, git의 동작을 확인한 기록이다. 주제마다 확인한 것의 표와 확인하지 않은 것의 목록을 둔다.

- 행마다 확인한 때와 방법을 적는다. 확인한 때는 날짜와 버전이고, 버전이 가리키는 환경은 [확인 환경](#확인-환경)에 있다.
- 방법은 넷이다. **실행**은 직접 돌려 본 결과이고, **코드**와 **문서**는 읽어서 안 것이며, **관찰**은 이 기록을 쓴 세션이 자기
  입력에서 본 것이다.
- Multica나 에이전트 CLI를 올리면 그 버전에 기대는 행을 다시 확인한다. 다시 확인한 행은 새 결과와 새 버전으로 고쳐 쓰고, 같은 사실을
  두 행에 두지 않는다.
- Steprail의 흐름을 끝까지 돌려 본 결과는 [Steprail을 돌려 본 것](#steprail을-돌려-본-것)에 따로 둔다. 그 흐름이 지금 어떻게
  동작하는지는 코드가 말한다.

## Multica

### 쓰기의 행위자

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| App API의 쓰기 | 2026-11-29 로컬 v0.13.0과 소스 v0.13.0+51, 2026-12-05 dev v0.14.1 | 실행, 코드 | 실행: 실행이 App API로 쓴 댓글은 `author_type=agent`로 기록됐고(스모크 시험에서도 그랬다), `source_task_id`에 실행의 id가 있었다. 코드: auth 미들웨어(`auth.go`)는 클라이언트가 보낸 `X-Actor-Source`, `X-Agent-ID`, `X-Task-ID`를 지우고 토큰에서 다시 찍는다. `mat_` 토큰에는 `X-Actor-Source: task_token`을 찍고, `resolveActor`(`handler.go`)는 그 표시를 보고 `agent`를 돌려준다 |
| 플러그인 브리지의 쓰기 | 2026-11-29 로컬 v0.13.0과 소스 v0.13.0+51 | 실행, 코드 | 실행: 브리지(`/api/plugin-bridge/v1`)의 댓글 쓰기가 201로 성공했고, 댓글은 `author_type=member`, 작성자는 런타임 소유자로 기록됐다. 플러그인 저장소 쓰기는 204로 성공했다. 훅 호출은 403 "hook endpoint is not allowed"로 끝났는데, 사람의 세션으로 한 같은 호출과 같은 결과였다. member 검사는 지났고 훅 주소의 허용 목록에서 막힌 것이다. 코드: 브리지의 `pluginSessionCaller`(`plugin_action.go`)는 `resolveActor`를 거치지 않고, `isMachineCredentialActor`를 확인하지 않은 채 actor를 member로 정한다. 댓글과 훅(`plugin_hook.go`)도 그 actor를 쓴다 |
| 브리지 댓글과 진짜 댓글의 구별 | 2026-11-29 로컬 v0.13.0 | 실행 | App API로 읽은 브리지 댓글에는 `via_plugin_id`가 없었고 `source_task_id`가 비어 있었다. 사람이 쓴 댓글과 같은 모양이었다 |
| 머신 자격 증명의 가드 | 2026-11-29 소스 v0.13.0+51 | 코드 | `RequireHumanActor`와 `isMachineCredentialActor`(`actor_guards.go`)는 `X-Actor-Source`가 `task_token`이나 `cloud_pat`인 요청을 거부한다. 라우터(`router.go`)는 이 가드를 `/api/cloud-billing`과 `/api/cloud-subscriptions`에 붙이고, 브리지의 라우트 묶음에는 붙이지 않는다 |
| 브리지로 status를 바꿀 수 있는가 | 2026-11-29 소스 v0.13.0+51 | 코드 | 없다. 브리지의 엔드포인트는 context, 이슈 읽기와 고치기, 댓글, 실행 메시지, 저장소, 훅뿐이다. 이슈 고치기(`PatchPluginIssue`)는 제목과 설명만 받고, `PatchIssueRequest`(`publicapi/v1/types.go`)에 status가 없다. status를 위한 플러그인 scope도 없다 |
| 개인 토큰으로 한 쓰기 | 2026-11-29 로컬 v0.13.0과 소스 v0.13.0+51 | 실행, 코드 | 실행: 개념 증명의 프로필에서 `~/.multica/profiles/<프로필>/config.json`에 소유자의 `mul_` 토큰이 있었다. 코드: `mul_` 토큰에는 `X-Agent-ID`가 없으므로 `resolveActor`가 `member`를 돌려준다 |
| 클라우드 노드 토큰 | 2026-11-29 소스 v0.13.0+51 | 코드 | `resolveActor`는 `X-Actor-Source`가 `task_token`일 때만 `agent`를 돌려준다. 그래서 클라우드 노드의 `mcn_` 토큰(`cloud_pat`)으로 한 쓰기도 `member`로 기록된다 |
| status 변경의 자격 | 2026-12-04 소스 v0.14.0 | 코드 | 서버는 요청이 개인 토큰(`mul_`)으로 왔는지 알고 문서 삭제를 그것으로 거절하지만, status 변경의 활동에는 남기지 않는다. 사람이 화면에서 옮긴 것과, 그 사람의 로그인을 쓰는 에이전트가 CLI로 옮긴 것이 타임라인에서 같다 |
| 로그인한 신원 | 2026-11-29 소스 v0.13.0+51 | 코드 | `multica user profile get --output json`의 `id`가 user id다. 실행 토큰으로 부르면 런타임 소유자의 id가 나오고, 에이전트라는 표시는 없다. 에이전트의 id는 `MULTICA_AGENT_ID`에만 있다 |

### status와 타임라인

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 타임라인의 모양 | 2026-11-29 소스 v0.13.0+51, 2026-12-04 dev v0.14.0 | 코드, 실행 | `multica issue timeline <이슈> --output json`(`GET /api/issues/{id}/timeline`)은 댓글과 활동을 한 배열로, 쪽을 나누지 않고 오래된 것부터 준다. 정렬은 `created_at`(초 단위 RFC 3339)과 UUIDv7 `id` 순이다. 종류마다 최신 2000건까지만 남기고, 잘랐다는 표시는 `X-Timeline-Truncated` 헤더뿐이며 CLI는 그것을 stderr에 경고로 찍는다. 실행: 활동 항목에도 UUIDv7 `id`가 있었다 |
| status 변경의 항목 | 2026-11-29 소스 v0.13.0+51, 2026-12-05 dev v0.14.1 | 코드, 실행 | `{"type":"activity","action":"status_changed","actor_type":"member\|agent\|system","actor_id":…,"created_at":…,"details":{"from":<이전 키>,"to":<새 키>}}`이고, `--action status_changed`가 이것만 거른다(`cmd_issue_timeline.go`). member에게만 `actor_name`이 붙고, member의 `actor_id`는 user id다. 실행 토큰으로 바꾼 status는 `resolveActor`를 거쳐 그 에이전트로 남는다. PR 자동화는 `actor_type`이 `system`이고 `actor_id`가 비어 있다. 실행이 실패한 뒤 서버가 `in_progress`를 `todo`로 되돌리는 변경은 항목을 남기지 않는다. 실행: member의 이동은 그 member의 user id와 이름으로, 실행의 이동은 그 에이전트로 남았다(스모크 시험) |
| status의 키 | 2026-11-29 소스 v0.13.0+51과 로컬 v0.13.0 | 코드, 실행 | 기본은 `backlog`, `todo`, `in_progress`, `in_review`, `blocked`, `done`, `cancelled`다. owner와 admin이 범주(unstarted, started, done, closed)를 정해 custom status를 더한다. `multica issue-status list --output json`이 `key`와 `category`를 준다. 다만 응답의 `category`는 안쪽의 범주 이름이 아니라, 그 status와 생명 주기가 같은 내장 status의 키다(`WireCategory`). 내장 status는 자기 키를, custom status는 범주에 따라 `todo`, `in_progress`, `done`, `cancelled`를 받는다. 로컬 v0.13.0에서 실행으로도 그랬다. `multica issue status <이슈> <키>`가 바꾸고, `--no-start`는 실행을 시작하지 않는다 |
| 실행이 status를 바꿀 수 있는가 | 2026-11-29 소스 v0.13.0+51 | 코드 | 있다. 실행 토큰으로 `multica issue status <이슈> <키>`나 `multica issue update --status`를 부를 수 있다. 이슈의 status를 바꾸는 데에는 역할 검사가 없다(`UpdateIssue`). 워크플로는 어느 status로 옮길지만 제한한다 |
| 실행이 시작되는 status 변경 | 2026-11-29 소스 v0.13.0+51, 2026-12-03 소스 v0.14.0, 2026-12-05 dev v0.14.1 | 코드, 실행 | 담당 에이전트가 있고, 이전 status가 정확히 `backlog`이며, 새 status의 실효 범주가 backlog, done, cancelled가 아닐 때다(`WillEnqueueRun`). 다른 status 사이의 변경은 시작하지 않는다. custom status는 범주로 풀리고, backlog처럼 일을 멈춰 두지 않는다. v0.13.0까지는 누가 바꿨는지 따지지 않는다. v0.14.0부터는 바꾼 사람이 그 에이전트를 호출할 수 있어야 한다(아래 행). 이슈에 끝나지 않은 차단 이슈가 있으면 시작하지 않고, 차단 이슈가 모두 끝날 때 시작한다. status 변경은 이미 도는 실행을 취소하지 않는다. 실행: member가 이슈를 backlog에서 `todo`로 옮기자 담당 에이전트의 실행이 시작되어 완료되었다(스모크 시험) |
| 에이전트를 호출할 수 있는 사람 | 2026-12-03 소스 v0.14.0 | 코드 | status 변경으로 실행을 거는 쓰기 경로도 `canInvokeAgent`를 검사한다. v0.13.0의 쓰기 경로는 모두 허용했다. private 에이전트는 그 owner만 호출할 수 있고 admin도 예외가 아니다. `public_to` 에이전트는 허용 목록(워크스페이스 전체 또는 특정 member)이 정한다. guest는 어느 에이전트도 호출하지 못한다. 호출할 수 없는 member가 이슈를 backlog 밖으로 옮기면, status 변경은 그 member의 것으로 남고 실행은 시작되지 않는다(`invocation_not_allowed`). 대신 Multica가 이슈에 호출할 수 있는 사람이 댓글로 멘션해 시작하라는 system 안내를 남기고, 차단 이슈가 끝날 때의 자동 시작도 거둔다 |
| 실행의 에이전트가 받는 status 규칙 | 2026-12-05 소스 v0.14.0 | 코드 | 프로젝트의 workflow 안내가 없으면, 이슈가 요구한 일을 시작할 때 `in_progress`를 먼저 쓰고, 넘기고 받아들여지기를 기다리면 `in_review`, 일이 이어지면 `in_progress`, 막히면 `blocked`다. `done`은 사람의 몫이고, 이 규칙은 built-in 키를 쓴다. workflow 안내가 있으면 그 단계와 명령, 또는 status마다의 뜻과 handoff를 따른다. 그 안내는 서버가 실행마다 만들어 넘긴다(`ProjectWorkflow.Brief`) |
| 프로젝트의 workflow | 2026-12-05 dev v0.14.0 | 실행 | `project list`의 프로젝트마다 `workflow_id`가 있다. dev의 기본 workflow는 built-in status 일곱 개에 handler가 없었고, 그 workflow가 목록에 둔 프로젝트도 `workflow_id`는 null이었다 |

확인하지 않은 것:

- 에이전트를 호출할 수 없는 member가 이슈를 backlog 밖으로 옮기는 장면. 스모크 시험은 돌린 사람이 에이전트의 owner인 경우만 본다.
- 자기 workflow를 둔 프로젝트에서 실행의 에이전트가 받는 status 규칙.

### 이슈의 구조와 목록

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 상위·하위 이슈와 단계 | 2026-11-29 소스 v0.13.0+51 | 코드, 문서 | `multica issue create --parent <이슈> --stage <N>`이 하위 이슈를 순서가 있는 단계로 묶는다. 단계가 있는 하위 이슈는 앞 단계의 하위 이슈가 모두 done이나 closed 범주가 될 때까지 기다리고, `issue get`의 `blocked_by`에 `via: stage`로 보인다. `multica issue children`이 단계별로 보인다 |
| 하위 이슈가 끝날 때 | 2026-11-29 소스 v0.13.0+51 | 문서 | 단계가 닫히면 상위 이슈의 담당 에이전트를 깨우고, 담당이 member면 인박스에 알린다. backlog에 있는 상위 이슈는 깨우지 않는다 |
| 이슈를 나누는 규칙 | 2026-11-29 소스 v0.13.0+51 | 문서 | 내장 스킬의 `sub-issues.md`는 기본을 이슈 하나에 에이전트 하나와 PR 하나로 둔다. 따로 병합하고 검증할 수 있으면서, 코드가 겹치지 않거나 다른 담당이 필요할 때만 나눈다. 층이 아니라 사용자에게 보이는 동작으로 나눈다 |
| 의존 | 2026-11-29 소스 v0.13.0+51과 로컬 v0.13.0, 2026-12-05 dev v0.14.1 | 코드, 문서, 실행 | `--blocked-by <이슈>`가 다른 이슈를 기다리게 하고, 순환은 거부된다. backlog가 아닌 이슈는 차단 이슈가 모두 끝나야 담당 에이전트의 실행이 시작되고, backlog 이슈는 그대로 머문다. 차단 관계는 status를 바꾸지 않는다. `issue list --blocked`가 기다리는 이슈를 찾는다. 실행: 차단 이슈가 끝나지 않은 동안 실행이 시작되지 않았고, 차단 이슈를 done으로 옮기자 실행이 시작되었다. 실행 토큰으로 건 `--blocked-by`도 이슈를 기다리게 했다(스모크 시험) |
| 차단 관계를 더할 때 | 2026-11-29 소스 v0.13.0+51, 2026-12-03 소스 v0.14.0 | 코드 | 차단 관계를 넣으면 트리거가 `blockers_done` 깨우기를 건다. 차단 이슈가 모두 끝나면 이슈의 담당을 깨우고, 담당이 member면 인박스에 알린다. 이슈가 backlog에 있으면 깨우지 않는다. v0.14.0부터는 이슈를 backlog에서 꺼낸 사람이 그 에이전트를 호출할 수 없었으면 깨우지 않는다. 이미 도는 실행은 멈추지 않는다. 이슈 자신이나 상위·하위 이슈 사이의 차단은 거부되고, 같은 차단 관계를 다시 넣는 것은 오류 없이 지나간다(`ON CONFLICT DO NOTHING`) |
| 프로젝트를 넘는 차단 | 2026-12-03 소스 v0.14.0 | 코드 | 같은 워크스페이스면 프로젝트를 가리지 않고 걸린다. 자기 자신과 순환은 거절한다. 차단 이슈가 모두 끝나 실행이 시작되는 판정도 프로젝트를 가리지 않는다. 읽는 사람이 볼 수 없는 프로젝트의 차단 이슈는 목록에서 빠진다. 볼 수 있으면 비공개 프로젝트의 차단 이슈도 제목과 함께 오고, JSON은 그것이 비공개인지 말하지 않는다(`IssueBlockerResponse`의 `private`에 JSON 태그가 없다) |
| 기다리는 이슈 | 2026-12-04 dev v0.14.0 | 실행 | `issue get`이 이슈를 기다리는 이슈를 `blocking`으로 준다. member 로그인으로 읽은 것에는 `blocking`이 빈 배열로 왔고, `issue list`의 같은 이슈에는 그 키가 없었다. 실행 토큰으로 읽은 것에는 다른 비공개 프로젝트의 기다리는 이슈가 `blocking`으로 왔고, `list_work_in_flight`가 그 이슈를 이 이슈를 기다리는 다른 프로젝트의 이슈로 보였다 |
| 원본 이슈 화면의 중복 표시 | 2026-12-04 dev v0.14.0 | 실행 | 시험 이슈 하나를 `multica issue status <이슈> cancelled --duplicate-of <원본>`으로 닫자, 원본의 웹 화면 속성 영역의 "관계"에 "중복 항목"으로 그 이슈의 키와 제목이 보였다. 원본의 활동에도 그 이슈를 이 태스크의 중복으로 표시했다는 기록이 남았다. CLI로 읽은 원본의 `issue get`에는 중복 항목의 목록이 없었다 |
| 이슈 번호 | 2026-12-05 소스 v0.14.1 | 코드 | 이슈를 만드는 트랜잭션 안에서 워크스페이스의 카운터를 하나 올려 그 값을 번호로 준다(`IncrementIssueCounter`). 번호는 워크스페이스 안에서 고유하고(`uq_issue_workspace_number`), `identifier`는 워크스페이스의 접두와 그 번호다. 단건과 목록의 모든 응답에서 이슈에 `number`가 있다 |
| 이슈 목록 | 2026-12-03 소스 v0.14.0, 2026-12-05 dev v0.14.1 | 코드, 실행 | `issue list`는 `--project` 없이 부르면 모든 프로젝트를 돌려준다. 쪽마다 100건이고, JSON의 이슈마다 `project_id`, `status_category`, 담당, `blocked_by`, `last_activity_at`이 있다. 프로젝트가 없는 이슈도 들어온다. guest에게는 속한 프로젝트의 이슈만 오고, 프로젝트가 없는 이슈는 가려진다(`projectaccess.Hidden`). 실행: 쉼표로 나눈 `--status`의 목록이 그 status의 이슈만 담았다(스모크 시험) |
| 우선순위와 일정 | 2026-11-29 소스 v0.13.0+51 | 코드 | 이슈에 `priority`, `start_date`, `due_date`, 보드 순서(`position`), label이 있고, `issue list`가 이것들로 거르고 정렬한다 |
| 프로젝트 | 2026-11-29 소스 v0.13.0+51 | 코드 | `multica project progress`와 `overview`가 진척, 주별 추이, 예측, 담당별 분해, 지금 그 프로젝트의 이슈에서 도는 에이전트를 보인다 |
| 프로젝트 설명 | 2026-12-03 소스 v0.14.0 | 코드 | 그 프로젝트의 모든 에이전트 실행 브리프에 들어간다 |

### 이슈 메타데이터

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 이슈 메타데이터 | 2026-12-03 소스 v0.14.0 | 코드 | 키는 50개, 값은 문자열, 수, 참거짓이고 합쳐 8KB까지다. 키는 `^[a-zA-Z_][a-zA-Z0-9_.-]{0,63}$`를 따른다. member와 실행 토큰 모두 쓸 수 있다. 타임라인에도 알림에도 남지 않고, 사이드바에 평문으로 보인다 |
| 사용자 정의 속성 | 2026-11-29 소스 v0.13.0+51 | 코드 | 값은 member도 실행 토큰도 쓸 수 있다. 정의는 사람인 owner와 admin만 만든다 |
| 메타데이터 쓰기 | 2026-12-04 dev v0.14.0과 소스 v0.14.0, 2026-12-05 소스 v0.14.1 | 실행, 코드 | 실행: 같은 값을 다시 쓰자 이슈의 `revision`과 `last_activity_at`이 그대로였다. 새 키를 쓰거나 키를 지우면 둘 다 올랐다. 코드: 키 하나씩 한 문장으로 쓰고 지운다. 조건부 쓰기와 여러 키를 한 번에 쓰는 길은 없어, 같은 키는 나중에 쓴 쪽이 남는다. 값이 지금과 같으면 아무것도 바꾸지 않는다. 바뀌면 이슈의 `revision`, `updated_at`, `last_activity_at`을 올리고 실시간 이벤트 `issue_metadata:changed`를 낸다(`SetIssueMetadataKey`). 50개 한도는 핸들러가 쓰기 전에 읽은 키로 세고, 8KB는 DB가 막는다. 없는 키를 지우면 아무것도 바꾸지 않고 성공으로 답한다(`DeleteIssueMetadataKey`). 이슈가 없을 때만 404다 |
| 메타데이터 필터 | 2026-12-04 소스 v0.14.0과 dev v0.14.0 | 코드, 실행 | `issue list --metadata <키>=<값>`은 서버가 JSONB 포함(`metadata @> …`)으로 거르므로, 키가 없는 이슈는 그 키의 필터에 걸리지 않는다. 거듭 주면 AND로 묶인다(도움말). CLI는 값을 JSON으로 읽지만 `--metadata`는 CSV로 읽는 목록 플래그라, `k="v"`를 그대로 주면 따옴표 때문에 거절한다(도움말의 `'"42"'` 예도 같다). 쌍 전체를 CSV 필드로 감싸 `"k=""v"""`로 준다. 실행: `issue metadata set --type string`으로 쓴 `12`와 `plan/a,b`는 문자열로 남았고, 그렇게 감싼 필터가 그 이슈만 찾았다. 다른 값의 필터는 아무것도 찾지 않았다. `steprail.repository`의 값으로 거른 `issue list` 한 번이 그 저장소를 기록한 시험 이슈 둘을 모두 주었다 |

### 댓글

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 댓글의 길이 | 2026-12-05 소스 v0.14.1 | 코드 | v0.14.1부터 댓글 본문은 65,536 code point까지다(`server/internal/fieldlimit/fieldlimit.go`의 `CommentContentMaxChars`). member나 API가 쓴 더 긴 댓글은 거절하고, 시스템이 쓴 댓글만 잘라 `… (truncated)`을 붙인다. v0.14.1의 CLI는 그보다 긴 본문을 보내기 전에 거절한다(`cmd_issue.go`의 `fieldlimit.CheckCommentContent`). v0.14.0에는 이 상한이 없다 |
| 댓글의 idempotency key | 2026-12-04 dev v0.14.0과 소스 v0.14.0 | 실행, 코드 | 실행: 답글에 `--idempotency-key`를 붙여 달았고 서버가 받았다. 같은 말로 다시 물어 같은 키로 보내자, 문의와 그 기록 모두 처음 댓글을 돌려받았고 새 댓글은 달리지 않았다. 코드: `--idempotency-key`는 작성자(종류와 id)와 워크스페이스마다 하나다. 같은 키로 다시 보내면 글이 달라도 처음 댓글을 지금 모습대로 돌려주고(`Idempotent-Replayed: true`), 알림과 실행을 새로 만들지 않는다. 이슈, 부모, 종류가 다르면 422, 처음 댓글이 지워졌으면 409다. 영수증은 7일 뒤에 지운다 |
| 댓글의 작성 시각 | 2026-12-05 소스 v0.14.1 | 코드 | `created_at`은 기본값 `now()`, 곧 댓글을 쓴 트랜잭션이 시작한 때다. 같은 이슈의 댓글 쓰기는 이슈 행을 갱신하며 차례로 커밋되므로, 먼저 시작한 쓰기가 나중에 보일 수 있다. `--since`는 `created_at`이 그 시각보다 늦은 것만 준다 |
| 시각 뒤의 댓글 | 2026-12-04 dev v0.14.0과 소스 v0.14.0 | 실행, 코드 | 실행: 읽은 자리의 초를 `--since`로 넘겨 새 댓글만 읽었고, 그 초에 읽은 댓글은 id로 걸러 다시 보이지 않았다. 코드: `issue comment list --since`는 작성 시각이 그 시각보다 뒤인 댓글을 작성 시각, id 순으로 2000개까지 준다. 응답의 시각은 초 단위(RFC 3339)라, 받은 시각을 다시 주면 같은 초의 댓글이 다시 온다. 고친 댓글은 다시 오지 않는다 |
| 댓글과 이슈의 활동 시각 | 2026-12-04 소스 v0.14.0과 dev v0.14.0 | 코드, 실행 | 코드: 댓글을 다는 문장이 그 이슈의 `updated_at`과 `last_activity_at`을 함께 올린다(`CreateComment`). 글을 바꾼 수정도 `last_activity_at`을 올린다. 메타데이터를 쓰는 문장은 `clock_timestamp()`로 찍는다. 실행: `issue list`의 `last_activity_at`은 마이크로초까지 왔다 |
| 댓글 목록의 작성자 | 2026-12-04 소스 v0.14.0 | 코드 | `issue comment list`의 댓글은 작성자를 `author_type`과 `author_id`로만 준다. 타임라인은 `actor_name`도 준다 |
| 댓글이 에이전트를 깨우는 길 | 2026-12-04 소스 v0.14.0 | 코드 | `computeCommentAgentTriggers`가 정한다. 첫 낱말이 `/note`인 댓글은 아무도 깨우지 않는다. 에이전트나 스쿼드를 멘션하면 그것만 깨운다. member나 `@all`만 멘션한 member의 댓글은 아무도 깨우지 않는다. member의 답글은 부모를 에이전트가 썼으면 그 에이전트를, 아니면 그 스레드가 이미 부른 에이전트를 깨운다. 그런 에이전트가 없고 부모를 member가 썼으면 아무도 깨우지 않는다. 그 밖의 member 댓글은 이슈의 담당이 에이전트면 그 에이전트를, 스쿼드면 리더를 깨운다. 담당이 member면 깨우지 않는다. Triage 이슈는 담당에게 넘기지 않고, status는 보지 않는다. 고친 댓글을 다시 라우팅할 때와 실행이 끝난 뒤 남은 댓글을 정리할 때도 `/note` 댓글은 건너뛴다. 받은편지함 알림은 `/note`와 관계없이 간다. 에이전트가 쓴 댓글은 담당 에이전트에게 넘어가지 않고 스쿼드 리더에게만 간다 |
| 멘션 | 2026-11-29 소스 v0.13.0+51 | 코드, 문서 | 댓글의 `[@이름](mention://agent/<id>)`는 그 에이전트의 실행을 시작한다. `mention://member/<user id>`는 실행을 시작하지 않고, 멘션된 사람을 구독자로 더하고 인박스에 `mentioned` 알림을 넣는다(`notification_listeners.go`). 내장 스킬의 `mentions.md`는 member 멘션이 댓글 경로로 알림을 보내지 않는다고 적어 코드와 다르다 |
| 댓글로 시작된 실행의 댓글 | 2026-11-29 로컬 v0.13.0, 2026-12-04 소스 v0.14.0, 2026-12-05 dev v0.14.1 | 코드, 실행 | 그 실행이 자기 이슈에 다는 댓글은 시작한 댓글이나 그 실행에 합쳐진 댓글의 스레드에 달려야 하고, 아니면 409다. 다른 이슈에 다는 댓글은 막지 않는다. 실행: 에이전트의 답이 시작 댓글의 스레드 아래에 달렸고, 실행이 다른 이슈에 단 댓글은 그 에이전트로 남았다(스모크 시험) |
| 댓글 고치기 | 2026-12-05 소스 v0.14.1과 dev v0.14.1 | 코드, 실행 | `multica issue comment update <댓글> --expected-revision N`으로 고친다. 작성자와 워크스페이스의 owner, admin만 고치고, 다른 사람은 403 "only comment author or admin can edit"이다. 작성자는 `author_type`과 id로 비교하므로 같은 에이전트의 다음 실행도 그 에이전트의 댓글을 고치고, 런타임 소유자가 owner나 admin이면 실행 토큰으로 member의 댓글도 고친다. 글이나 첨부가 바뀌거나 스레드를 해결하거나 풀면 `revision`이 오르고 `updated_at`이 바뀐다. 반응은 `revision`만 올린다. 고친 기록은 남지 않고, 타임라인 항목도 알림도 없다. 글이 바뀌면 그 댓글이 시작한 실행을 취소하고 새 댓글처럼 라우팅을 다시 돈다(`retriggerEditedComment`). 그래서 고친 글이 멘션한 에이전트만이 아니라 담당 에이전트도 다시 불릴 수 있다. 도움말은 멘션한 에이전트만 말한다. 실행: 실행이 고친 플랜 리비전의 `updated_at`이 `created_at`보다 뒤였다(스모크 시험) |
| 스레드 해결 | 2026-12-05 소스 v0.14.1과 dev v0.14.1 | 코드, 실행 | `multica issue comment resolve <댓글>`(v0.10.0부터)은 그 이슈를 볼 수 있는 member 누구나 한다(`ResolveComment`, `loadCommentForActor`). 작성자나 admin만 하는 고치기와 다르다. 한 스레드에서 해결된 댓글은 하나뿐이라, 다른 댓글을 해결하면 앞의 것은 풀린다. 웹은 루트가 해결된 스레드를 "해결됨" 막대로 접는다. 해결은 에이전트를 부르는 계산(`computeCommentAgentTriggers`)을 거치지 않고, 이슈에 이벤트 wakeup으로 `comment.resolved`를 등록한 경우에만 이벤트를 낸다. 타임라인과 댓글 목록은 `resolved_at`을 준다. 실행: member가 실행이 쓴 댓글의 스레드를 해결하자 타임라인이 그 댓글을 해결된 것으로 주었다(스모크 시험) |

확인하지 않은 것:

- 상한을 넘는 댓글을 v0.14.1 배포의 서버가 실제로 거절하는 것.

### 받은편지함과 알림

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 알림 | 2026-12-03 소스 v0.14.0 | 코드 | 받은편지함 항목은 댓글을 쓴 행위자를 뺀 구독자에게만 생긴다(`notifyIssueSubscribers`). OS 알림은 댓글의 첫 부분을 날 텍스트 한 줄로 보인다. 댓글 메일 알림과 모바일 푸시는 없다. 웹의 받은편지함은 아래 행에 있다 |
| 구독 | 2026-12-04 소스 v0.14.0 | 코드 | 이슈에 댓글을 단 사람은 그 이슈를 구독한다(`commenter`) |
| 받은편지함의 읽음 | 2026-12-04 소스 v0.14.0 | 코드 | 받는 사람마다 따로 있다. 웹은 이슈를 화면에 여는 동안 그 이슈의 항목을 읽음으로 한다. 댓글을 쓴 사람 자신에게는 항목이 오지 않는다 |
| 받은편지함 | 2026-12-04 dev v0.14.0 | 실행 | 실행이 두 이슈에 쓴 플랜 리비전, 문의 기록, 단계 보고, 검토 요약, 관계 댓글, 문의가 그 이슈들을 만든 사람의 받은편지함에 하나씩 들어왔다. 웹의 받은편지함은 알림을 이슈마다 한 행으로 묶는다. 기본인 "간결하게 표시"는 행에 이슈 제목만 보인다. 그것을 끄면 둘째 줄에 마지막 알림의 행위자와 댓글 원문을 한 줄로 말줄임한다. 행에 마우스를 올리면 카드가 마지막 댓글의 원문을 줄바꿈째 네 줄까지 보인다. 첫 줄 뒤의 `> **리뷰:** …` 같은 Markdown 기호도 그대로다. 그래서 첫 줄 아래 인용 블록이 네 줄을 채우는 문의는 카드에 물음이 보이지 않았다. `/note`로 시작한 댓글도 알림이 되고, 행과 카드에 `/note`가 그대로 보였다. 터치 화면에는 카드가 없다 |
| 에이전트가 다루는 받은편지함 | 2026-12-05 소스 v0.14.0과 dev v0.14.0 | 코드, 실행 | 실행에 싣는 내장 스킬 `multica-platform`의 `references/inbox.md`가 규칙을 정한다. 실행은 런타임 소유자가 직접 또는 위임을 거쳐 시작했을 때만 그 소유자의 받은편지함을 읽고 바꾸고, 그 밖의 실행은 읽기까지 403으로 거절된다고 적는다. 알림은 지우지 않고 보관하며, 읽음과 보관은 앱의 받은편지함에 바로 보인다. 내장 스킬은 실행에만 실린다. dev 배포의 `multica skill list`에는 나오지 않았고, 사람의 에이전트 CLI에 설치하는 명령도 없다. 로컬 세션의 `multica` CLI는 사람으로 로그인해 있어 `inbox`와 `issue list --assignee-id`가 그 사람의 것을 읽는다 |

### 런타임 프로필과 실행 환경

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 커스텀 런타임 프로필로 실행이 걸린다 | 2026-11-29 로컬 v0.13.0 | 실행 | `multica runtime profile create --protocol-family claude --command-name <이름>`로 런타임이 생겼다. 그 런타임으로 `multica agent create`한 에이전트에게 이슈를 맡기자 실행이 걸렸다. `--command-name`은 데몬의 PATH에서 찾았다 |
| 명령의 모양 | 2026-11-29 소스 v0.13.0+51 | 코드, 문서 | `command_name`은 토큰 하나여야 한다(`runtime_profile.go`의 검증). 고정 인자 `fixed_args`는 UI와 REST로만 정하고 CLI로는 정하지 못한다. 실행 인자는 `<명령> <fixed_args> <Multica의 프로토콜 인자> <에이전트의 사용자 인자>` 순서다 |
| 에이전트의 이름 | 2026-12-04 소스 v0.14.0 | 코드 | 에이전트는 워크스페이스에 속하고 런타임 하나에 묶인다. 이름은 워크스페이스 안에서 유일하다(마이그레이션 046의 `agent_workspace_name_unique`). 같은 이름으로 만들거나 바꾸면 거절된다 |
| 약속된 환경 변수 | 2026-11-29 소스 v0.13.0+51 | 문서 | `MULTICA_TOKEN`, `MULTICA_TASK_ID`, `MULTICA_AGENT_ID`, `MULTICA_WORKSPACE_ID`, `MULTICA_SERVER_URL` 다섯 개만 "integration contract"다. `MULTICA_TASK_CONFIG_ROOT`, `MULTICA_DAEMON_PORT`, `MULTICA_AGENT_NAME`, `MULTICA_TASK_SLOT`, `MULTICA_REPO_CHECKOUT_MODE` 등은 바뀔 수 있다고 적혀 있다. 에이전트의 사용자 환경 변수는 `MULTICA_` 변수를 덮어쓰지 못한다 |
| 실행 토큰이 환경 변수로 온다 | 2026-11-29 로컬 v0.13.0 | 실행 | 커스텀 런타임의 명령은 `MULTICA_TOKEN`(`mat_`로 시작하는 44자)을 환경 변수로 바로 받았다. 기본 Claude 런타임은 토큰을 `MULTICA_TASK_ENV_FILE`이 가리키는 파일에 두었다 |
| 버전 확인 호출의 환경 | 2026-11-29 소스 v0.13.0+51 | 코드 | 데몬이 `<명령> --version`과 모델 확인으로 부르는 호출은 데몬의 환경을 그대로 받고, 실행의 변수는 받지 않는다(`withProbeDirectory`의 주석) |
| 새 런타임 프로필의 등록 | 2026-12-03 dev v0.14.0 | 실행 | 떠 있던 데몬이 새 런타임 프로필의 런타임을 재시작 없이 등록했다 |
| 실행 안의 `multica` | 2026-12-03 소스 v0.14.0 | 코드 | 데몬은 실행 환경의 PATH 앞에 자기 CLI의 폴더를 넣고 `MULTICA_CLI_PATH`를 준다(`daemon/task_cli.go`). 그래서 실행 안의 단계 도구는 데몬과 같은 버전의 `multica`를 쓴다 |
| 작업 폴더 | 2026-11-29 로컬 v0.13.0 | 실행 | 실행의 폴더는 `<workspaces root>/<워크스페이스>/<이슈>/` 아래의 `workdir`이었다. 그 옆에 `output`, `logs`, `multica-config`가 있었다. `workdir`에는 `.multica/daemon_task_context.json`, `CLAUDE.md` 브리프, `.claude/`가 있었다 |
| 커스텀 런타임 프로필의 프로세스 | 2026-12-04 소스 v0.14.0 | 코드 | 데몬은 커스텀 런타임 프로필의 명령을 다음 턴에 다시 쓰려고 살려 두지 않고, 실행마다 새로 띄운다(`selectTaskWarmPool`). 래퍼 프로세스는 그 실행의 에이전트와 함께 끝난다 |

확인하지 않은 것:

- 실행 토큰이 실행이 끝난 뒤에도 유효한지. 문서는 최대 24시간이라고 적는다.

### 데몬이 에이전트 CLI를 돌리는 방식

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| `claude` 계열 명령이 끝나는 조건 | 2026-11-29 소스 v0.13.0+51과 로컬 v0.13.0 | 코드, 실행 | stdout에 `{"type":"result","is_error":false,…}` 줄을 쓰고 종료 코드 0으로 끝나야 완료다. 프롬프트는 stdin의 JSON 한 줄로 온다. 버전 확인은 `<명령> --version`이고 10초 안에 답해야 한다. 실행: stream-json을 내지 않고 끝난 명령의 실행은 "claude stream ended without terminal result"로 끝났다 |
| 턴이 끝날 때 | 2026-12-04 소스 v0.14.0 | 코드 | 데몬은 Claude 프로세스의 표준 입력을 닫고 1.5초를 기다린 뒤, 끝나지 않으면 프로세스 묶음에 SIGTERM을, 유예 뒤 SIGKILL을 보낸다(`claudeProcess.Close`). 래퍼가 에이전트 CLI가 끝난 뒤 네트워크를 쓰는 일을 마칠 시간은 보장되지 않는다 |
| 세션 이어받기의 재시도 | 2026-12-04 소스 v0.14.0 | 코드 | 이전 세션을 이어받지 못하면 데몬은 같은 실행 안에서 새 세션으로 한 번 다시 띄운다 |
| Codex의 명령과 인자 | 2026-11-29 소스 v0.13.0+51 | 코드 | 데몬은 런타임 프로필의 명령을 `<고정 인자> app-server --listen stdio:// <MULTICA_CODEX_ARGS> <에이전트의 custom_args>`로 띄운다. 서비스 등급이 priority면 `--enable fast_mode`를 더한다(`pkg/agent/codex.go`의 `buildCodexArgs`). `-c`는 뒤의 것이 이긴다고 데몬의 주석이 적는다 |
| 실행마다 쓰는 `CODEX_HOME` | 2026-11-29 소스 v0.13.0+51 | 코드 | 데몬은 실행마다 `CODEX_HOME`을 따로 두고 `~/.codex`의 `config.toml`을 복사한다. 첫머리에 `sandbox_mode`의 관리 블록을 둔다. macOS에서는 버전과 관계없이 `danger-full-access`이고, Linux에서는 일부러 `danger-full-access`다(`execenv/codex_sandbox.go`). `auth.json`은 `~/.codex`의 것을 가리키는 링크다 |
| Codex 스레드의 `cwd` | 2026-11-29 소스 v0.13.0+51 | 코드 | `thread/start`와 `thread/resume`은 `cwd`로 실행의 작업 폴더(`env.WorkDir`)를 보내고, `approvalPolicy`와 `sandbox`는 비워 둔다 |
| Codex 실행의 안내 | 2026-11-29 소스 v0.13.0+51 | 코드 | 데몬은 Codex 실행의 안내를 `{작업 폴더}/AGENTS.md`에 쓴다(`execenv/runtime_config.go`) |
| Codex의 승인 요청 | 2026-11-29 소스 v0.13.0+51 | 코드 | 데몬은 명령, 파일 변경, MCP elicitation 요청을 모두 받아들이고, `item/permissions/requestApproval`에는 요청한 `network`와 `fileSystem`을 그 턴 동안 준다(`pkg/agent/codex.go`). 그래서 `approval_policy = "never"`가 아니면 에이전트가 샌드박스를 넓혀 달라고 청해 받을 수 있다 |
| Codex의 버전 확인 | 2026-11-29 소스 v0.13.0+51 | 코드 | 런타임 프로필을 등록할 때 `<명령> --version`을 10초 안에 돌리고, 첫 `x.y.z`를 읽는다. 실행 중 턴이 시간을 넘기면 실행의 환경 변수를 둔 채 `--version`을 다시 돌린다. 모델 목록은 `debug models`로 읽는다 |

### 실행의 목록과 동시 실행

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 이슈의 실행 | 2026-12-03 소스 v0.14.0 | 코드 | `issue runs <이슈>`는 실행마다 status(queued, running, completed, failed, cancelled 등), 시각, `failure_reason`을 돌려준다 |
| 에이전트의 실행 목록 | 2026-11-29 로컬 v0.13.0 | 실행 | `multica agent tasks`는 `issue_id`를 채웠고, 댓글로 시작된 실행에는 `trigger_comment_id`도 채웠다. `trigger_thread_id`는 비어 있었다 |
| Autopilot | 2026-12-03 소스 v0.14.0 | 코드, 문서 | 일정, 웹훅, 수동으로 시작한다. `create_issue`는 이슈를 만들어 에이전트에게 맡기고, `run_only`는 이슈 없이 실행을 건다. 커스텀 런타임 프로필의 명령은 그 프로토콜 계열의 에이전트 CLI처럼 말해야 한다 |
| 같은 에이전트의 실행 | 2026-12-05 소스 v0.14.1 | 코드 | 데몬은 같은 이슈와 같은 에이전트의 실행이 꺼내졌거나 돌고 있으면 그 에이전트의 다음 실행을 꺼내지 않는다. 에이전트는 자기 런타임에서만 실행되고, 런타임이 online일 때만 꺼낸다(`server/pkg/db/queries/agent.sql`의 `ClaimAgentTask`). 다른 에이전트의 실행은 같은 이슈에서 나란히 돈다 |
| 담당을 바꾼 뒤의 실행 | 2026-12-05 소스 v0.14.1 | 코드 | 담당을 바꿔도 이전 담당의 실행은 취소되지 않고, 새 담당의 실행이 나란히 돈다(`server/internal/handler/issue.go`의 `UpdateIssue`, MUL-4113). 여러 이슈를 한 번에 고치는 `BatchUpdateIssues`도 같다. 이전 담당의 실행을 멈추는 `stop_previous_assignee_runs`는 status를 옮겨 프로젝트 workflow의 단계로 넘길 때만 쓰이고, 웹의 넘김 창에서 고른다 |
| squad 이슈의 실행 | 2026-12-05 소스 v0.14.1 | 코드 | squad에 맡긴 이슈는 squad의 리더가 실행된다(`server/internal/service/issue_trigger.go`). 리더가 같은 이슈에서 구성원을 멘션하면 구성원도 그 이슈에서 실행된다. 리더는 `multica squad get <id>`의 `leader_id`, 구성원은 `multica squad member list <id>`가 준다 |
| 스쿼드 리더의 역할 | 2026-12-05 소스 v0.14.1 | 코드 | 서버가 리더의 실행마다 붙이는 스쿼드 운영 프로토콜은 리더를 조정자로 둔다. 같은 이슈에 구성원을 @멘션하는 댓글 하나로 일을 넘기고, 넘긴 뒤에는 코드를 쓰지도 파일을 열지도 말라고 지시한다(`server/internal/handler/squad_briefing.go`). 데몬은 리더의 실행을 사용자의 저장소 작업 트리에 묶지 않는다(`server/internal/daemon/local_directory.go`) |
| 스쿼드의 구성원 | 2026-12-05 소스 v0.14.1 | 코드 | `multica squad member list <스쿼드> --output json`은 구성원마다 `member_type`(`agent`, `member`), `member_id`, `role`을 준다. 리더는 `multica squad get <스쿼드>`의 `leader_id`다 |
| 이슈를 취소했을 때 도는 실행 | 2026-12-05 소스 v0.14.1 | 코드 | status를 cancelled로 바꿔도 도는 실행과 기다리는 실행은 취소되지 않는다(MUL-4465, `UpdateIssue`와 `BatchUpdateIssues`). 이슈를 지우면 취소된다 |
| 실패한 실행의 재시도 | 2026-12-05 소스 v0.14.1 | 코드 | 실패 사유가 재시도할 수 있는 것이면, 서버는 실패를 기록하는 트랜잭션 안에서 그 실행의 재시도를 만든다(`server/internal/service/task.go`, MUL-4351) |
| 재배정 뒤 도는 실행 | 2026-12-05 dev v0.14.1 | 실행 | 실행 중에 담당을 에이전트에서 member로 바꿨어도 Multica는 그 실행을 멈추지 않았다 |
| 실행 토큰으로 스쿼드 읽기 | 2026-12-05 dev v0.14.1 | 실행 | 스쿼드에 배정한 이슈에서 리더의 실행이 부른 `open_issue`가 쓸 수 없다거나 읽지 못했다는 문장을 붙이지 않았다. 그 판정은 실행 토큰으로 `squad get`과 `squad member list`를 읽으므로, 둘 다 읽힌 것으로 본다. `squad member list`에는 리더도 role `leader`로 있었다 |
| 스쿼드의 리더와 구성원의 실행 | 2026-12-05 dev v0.14.1 | 실행 | 리더가 한 댓글에서 구성원 둘을 멘션하자 두 구성원의 실행이 같은 이슈에서 거의 동시에 시작했다. 구성원의 실행이 실패하자 리더가 다시 실행되어 그 실패를 다뤘다 |

확인하지 않은 것:

- 서로 다른 기계의 데몬에서 한 이슈의 두 실행이 나란히 쓰는 장면. 2026-12-05에는 한 기계의 데몬으로만 확인했다.

### 도는 실행의 조종

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 웹의 댓글 입력창 | 2026-12-04 소스 v0.14.0 | 코드 | 이슈의 에이전트가 도는 동안 단 댓글을 받는 에이전트마다 넷 가운데 하나로 보낸다. 도는 턴에 넣기, 턴이 끝난 뒤 새 실행으로 넘기기, 턴을 멈추고 이 댓글로 새로 시작하기, 부르지 않기다. 입력창의 기본은 넣기다. 파일이 붙은 댓글과 고치는 댓글은 넣지 못한다 |
| 넣을 수 있는 턴 | 2026-12-04 소스 v0.14.0 | 코드 | 서버가 실행마다 `can_supplement`로 알린다. 데몬이 실행을 시작할 때 그 에이전트 CLI와 버전이 추가 메시지를 받는다고 알린 실행이어야 하고, 댓글을 다는 사람이 그 에이전트를 부를 수 있어야 한다. 버전의 하한은 Claude Code 2.1.110, Codex 0.100.0이다. 커스텀 런타임 프로필도 Hermes 계열이 아니면 같이 판단한다 |
| 조종하는 CLI | 2026-12-04 소스 v0.14.0 | 코드 | `multica issue comment add`의 `--steer <실행>`과 `--steer-active`가 같은 일을 한다. 에이전트는 한 실행에 3개까지, 모든 에이전트를 합쳐 10개까지 넣는다. `multica issue cancel-task`는 도는 실행이나 기다리는 실행을 취소한다 |
| Claude Code에 전하는 길 | 2026-12-04 소스 v0.14.0 | 코드 | 데몬이 stream-json의 `initialize` 제어 요청으로 `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Stop` 훅을 걸고, 다음 훅 응답에 댓글을 실어 보낸다. 댓글은 새 사용자 프롬프트가 아니라 다음 도구 경계에서 모델에게 간다. 조종을 켜도 데몬이 Claude Code에 더하는 인자는 없다 |
| Codex에 전하는 길 | 2026-12-04 소스 v0.14.0 | 코드 | 데몬이 app-server에 `turn/steer`(`threadId`, `expectedTurnId`, `input`)를 보내 도는 턴에 입력을 더한다 |
| 넣지 못한 댓글 | 2026-12-04 소스 v0.14.0 | 코드 | 턴이 받기 전에 끝나면, 그 댓글은 보통의 호출처럼 다음 실행을 시작한다 |
| 턴이 끝난 뒤 단 댓글 | 2026-12-04 dev v0.14.0 | 실행 | 실행이 이미 끝난 이슈에 `--steer-active`로 단 댓글은 다음 실행을 시작했다. 그 실행은 댓글대로 고쳐 같은 이슈 브랜치에 커밋하고, PR 명령으로 열린 풀 리퀘스트를 고쳤다 |
| Steprail의 래퍼를 거칠 때 | 2026-12-04 래퍼의 코드 | 코드 | `steprail-claude`는 Claude Code가 되므로 데몬의 표준 입력과 출력이 그대로 Claude Code에 닿는다. `steprail-codex`는 스레드를 여는 요청의 `cwd`만 바꾸고 나머지 줄은 그대로 넘긴다 |
| 래퍼를 거쳐 도는 턴의 조종 | 2026-12-04 dev v0.14.0, Claude Code 2.1.336 | 실행 | 실행이 셸에서 2분 동안 도는 반복을 돌리는 사이 `--steer-active`로 댓글을 달았다. 같은 실행 안에서, 반복이 끝난 다음 도구 경계에 에이전트가 그 댓글을 받았다. 에이전트는 플랜 리비전을 다시 올리고 댓글대로 커밋했다 |

확인하지 않은 것:

- `steprail-codex`를 거친 조종.

### 사용량과 한도

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 사용량 기록 | 2026-11-29 소스 v0.13.0+51, 2026-12-04 소스 v0.14.0 | 코드 | 데몬이 실행마다 provider, 모델, 입력·출력·캐시 읽기·캐시 쓰기 토큰을 보고하고 서버가 `task_usage`에 남긴다. `multica issue usage <이슈>`와 `multica runtime usage <런타임>`이 합계를 보인다. 비용(`cost_usd_ticks`)은 제공자가 직접 알려 줄 때만 남고(코드의 주석은 그런 예로 xAI를 든다), 알려 주지 않은 실행은 `uncosted`로 센다. 웹은 그런 토큰을 모델 가격표로 어림한다. 이슈의 실행 창이 누적 비용과 실행별 시간을, 워크스페이스의 사용량 화면이 프로젝트별 합계를 보인다 |
| 서브에이전트의 사용량 | 2026-12-04 소스 v0.14.0 | 코드 | Claude 실행은 마지막 결과의 `modelUsage`로 서브에이전트 몫까지 센다. Codex 실행은 추적하는 스레드의 알림만 읽으므로, 서브에이전트 스레드의 토큰은 빠질 것으로 보인다 |
| Multica의 한도 | 2026-11-29 소스 v0.13.0+51 | 코드 | 실행의 시간 한도(`TimeoutMs`)와 autopilot 실행 수의 쿼터가 있다. 비용이나 토큰의 한도는 찾지 못했다 |

확인하지 않은 것:

- 한도에 닿은 실행이 Multica에 어떻게 끝나는지.

### 저장소와 풀 리퀘스트

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 저장소 주소 | 2026-11-29 로컬 v0.13.0 | 실행 | `multica repo add`는 `file://` 주소를 거부했다. http(s)와 ssh 주소를 받는다 |
| 같은 저장소의 판단 | 2026-12-04 소스 v0.14.0 | 코드 | 데몬의 `repoIdentity`와 웹의 `repositoryIdentity`가 같은 규칙으로 저장소의 중복을 판단한다. scheme, 사용자 이름, 기본 포트(http 80, https 443, ssh 22, git 9418), 경로 끝의 `.git`을 떼고, 호스트는 소문자로, 경로는 대소문자 그대로 둔 `호스트/경로`다. scp 꼴(`git@host:path`)도 같은 값이 된다. 읽지 못하는 주소는 문자열이 같을 때만 같다 |
| 저장소 자원 | 2026-12-04 dev v0.14.0 | 실행 | ref를 고정하지 않은 `github_repo` 자원의 `resource_ref`에는 `url`만 있었다 |
| 저장소 자원의 고정 ref | 2026-12-04 dev v0.14.0 | 실행 | 비공개 시험 프로젝트에 `multica project resource add --url <주소> --ref develop`으로 저장소 자원을 달자 `resource_ref`에 `ref: develop`이 들어갔다. 원격의 `develop`이 clone 뒤에 생긴 checkout에서 단계 도구의 `create_issue`로 그 프로젝트에 이슈를 만들자, 답이 기준 브랜치를 프로젝트가 고정한 `develop`이라고 알렸고 `origin/develop`을 가져왔다 |
| 고정한 ref | 2026-11-29 소스 v0.13.0+51 | 코드 | 프로젝트의 저장소 자원이 고정하는 ref는 git이 푸는 무엇이든 된다(`repo checkout --ref`: branch, tag, or commit). 서버와 데몬은 셋을 가르지 않는다 |
| 저장소 checkout | 2026-11-29 로컬 v0.13.0과 소스 v0.13.0+51 | 실행, 코드 | 실행: 데몬은 `<workspaces root>/.repos/<워크스페이스>/` 아래에 저장소의 bare 캐시를 두었다. 한 실행의 `workdir`에 남은 checkout은 그 캐시의 worktree가 아니라 `.git` 디렉터리를 가진 일반 clone이었고, 브랜치는 `main`이었다. 그 checkout을 무엇이 만들었는지는 확인하지 않았다. 코드: `multica repo checkout`은 기본으로 bare 캐시에서 git worktree를 만들어 `.git`이 작업 폴더 밖을 가리키는 파일이 되고, `MULTICA_REPO_CHECKOUT_MODE=isolated`이면 작업 폴더 안에 `.git`을 둔 `--local` clone을 만든다. 문서는 isolated를 Linux와 Windows의 Codex 실행에만 둔다고 적는다. 브랜치 이름은 `agent/<에이전트>/<작업 키>`다 |
| checkout의 모양 | 2026-11-29 로컬 v0.13.0 | 실행 | `multica repo checkout`은 작업 폴더 아래 `<저장소 이름>/`에 데몬의 bare 캐시에서 git worktree를 만들었다. `.git`은 캐시 안의 `worktrees/<이름>`을 가리키는 파일이었고, `refs/remotes/origin/HEAD`가 있었다. 브랜치는 `agent/<에이전트>/<작업 키>`였다 |
| 같은 이슈의 다음 실행 | 2026-11-29 로컬 v0.13.0, 2026-12-05 dev v0.14.1 | 실행 | v0.13.0: 같은 checkout 폴더를 다시 썼고, 실행마다 기본 브랜치에서 새 브랜치 `agent/<에이전트>/<작업 키>`를 만들어 옮겼다. 앞 실행의 커밋은 새 브랜치에 없었고, 커밋하지 않은 파일은 남았다. v0.14.1: 실행마다 작업 폴더를 새로 만들었지만, 같은 에이전트의 실행은 그 이슈에서 앞서 만든 폴더의 checkout을 다시 썼다 |
| 같은 이슈를 맡은 다른 에이전트의 checkout | 2026-12-05 dev v0.14.1 | 실행 | 에이전트마다 자기 작업 폴더에 checkout을 만들었고, 모두 데몬의 bare 캐시 하나의 worktree였다. 한 worktree가 checkout한 브랜치를 다른 worktree는 checkout하지 못했다(git: `is already used by worktree`) |
| 이미 있는 checkout | 2026-12-05 소스 v0.14.1 | 코드 | `multica repo checkout`은 작업 폴더에 checkout이 이미 있으면, 그것이 이 작업의 브랜치에 있거나, 커밋하지 않은 변경, 추적하지 않는 파일, 어느 원격 추적 ref에도 없는 커밋을 가졌을 때 그대로 둔다. 아니면 `reset --hard`와 `clean -fd`로 비우고 기본 브랜치에서 새 브랜치를 만든다(`daemon/repocache/cache.go`의 `keepReason`) |
| 실행의 커밋 신원 | 2026-11-29 로컬 v0.13.0 | 실행 | 작성자와 커미터는 Multica가 worktree 설정에 넣은 `multica-identity.config`의 신원이었다. 데몬이 bare 캐시에 둔 `prepare-commit-msg` 훅이 워크스페이스 설정에 따라 `Co-authored-by: multica-agent <github@multica.ai>`를 더했다 |
| push | 2026-11-29 소스 v0.13.0+51 | 코드 | 데몬은 push하지 않고, 실행 안의 에이전트가 한다 |
| 에이전트가 받는 안내 | 2026-11-29 소스 v0.13.0+51 | 코드, 문서 | 내장 스킬의 `issues.md`는 코드를 바꾼 실행이 마지막 댓글 전에 PR을 열거나 고치라고 하고, 이슈 키를 PR 제목(우선)이나 브랜치에 넣으라고 한다. 데몬의 안내는 할 일을 넘긴 이슈를 `in_review`로 옮기라고 한다(`runtime_config_sections.go`). 고정한 ref가 브랜치면 `gh pr create --base <그 브랜치>`로 열라고 하고, 태그나 커밋이면 대상 브랜치를 확인하라고 한다 |
| PR을 연 신원 | 2026-12-03 dev v0.14.0 | 실행 | 두 PR의 작성자는 이 기계의 `gh` 로그인 계정이었다 |
| PR을 이슈에 잇는 키 | 2026-11-29 소스 v0.13.0+51 | 코드 | PR의 제목이나 브랜치 이름에 이슈 키가 있으면 잇는다. 본문은 `Closes APP-12`처럼 닫는 낱말 바로 뒤의 키만 잇는다. 커밋 메시지는 읽지 않는다. 키는 `(?i)\b([a-z][a-z0-9]{0,9})-(\d+)\b`로 찾고, 접두어는 대소문자 없이 워크스페이스의 것과 맞춘다(`handler/github.go`). 그래서 `steprail/APP-12`는 `APP-12`로 이어진다 |
| PR을 잇는 데 필요한 것 | 2026-11-29 소스 v0.13.0+51, 2026-12-03 dev v0.14.0, 2026-12-05 소스 v0.14.1 | 코드, 실행 | Multica는 연동으로 받아 미러한 PR만 이슈에 잇는다. GitHub는 워크스페이스에 연결한 GitHub App과 웹훅 비밀(`GITHUB_WEBHOOK_SECRET`)이, GitLab, Forgejo, Gitea는 토큰 연결과 `MULTICA_VCS_INTEGRATION_ENABLED`가 있어야 한다. 미러한 PR은 위의 키로 저절로 이어지고, `multica issue pull-requests link`로 손으로 잇는다. 미러하지 않은 PR의 link는 CLI가 404를 "is not in this workspace yet"로 알린다(`server/cmd/multica/cmd_issue.go`). 이어진 PR은 `issue pull-requests <이슈>`로만 읽고, 이슈 JSON과 타임라인은 싣지 않는다. 실행: GitHub App도 VCS 연결도 없는 워크스페이스(`/api/workspaces/{id}/github/installations`의 `configured: false`)에서 실행이 연 PR은 이슈에 이어지지 않았고, `multica issue pull-requests`는 빈 목록을 돌려주었다. 이슈에서 PR로 가는 길은 단계 도구의 PR 댓글뿐이었다. Steprail을 들인 다른 저장소의 세션은 그런 워크스페이스에서 연 PR의 link가 20분 뒤에도 그렇게 거절되었다고 보고했다 |
| PR이 바꾸는 status | 2026-11-29 소스 v0.13.0+51 | 코드 | 열기, 초안, 리뷰 준비, 병합 없는 닫기는 status를 바꾸지 않는다. 이어진 PR이 모두 병합되면 워크스페이스가 정한 status(기본은 Done)로 옮긴다. 이 변경은 `actor_type`이 `system`이고 `details`에 `source: pr_automation`이 붙는다. 이슈마다 `--pr-auto-complete off`로 끈다. 병합은 실행을 시작하지 않는다. 그 이슈를 기다리던 이슈의 차단은 status 변경의 트리거로 풀린다 |

확인하지 않은 것:

- GitHub App을 연결한 워크스페이스에서 PR이 이슈에 이어지는 것과, 이어진 PR이 병합될 때 이슈의 status가 바뀌는 것. 둘 다 코드로만 읽었다.

### 문서와 웹 화면

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 문서 | 2026-11-29 소스 v0.13.0+51, 2026-12-03 소스 v0.14.0 | 코드 | `multica doc`이 리비전 기록과 댓글이 있는 문서를 다룬다. 문서는 Tiptap 편집기로 보인다. Mermaid, 표, 이미지는 그려지고 `<details>`는 없다. 저장한 Markdown은 편집기의 형식으로 바뀔 수 있다. 내용은 2MB까지이고, 쓸 때마다 버전이 남는다. 같은 작성자가 같은 실행에서 30분 안에 고친 것은 한 버전으로 합쳐진다. member와 실행 토큰 모두 쓸 수 있고, 실행 토큰의 쓰기는 agent로 남는다. 쓰기는 알림을 만들지 않는다. 문서를 프로젝트에 잇는 필드는 없다. 고칠 때 보낸 `--base-revision`이 지금보다 오래되었으면, 실시간 편집 서비스가 그 revision의 내용을 바탕으로 두 편집을 합치고 같은 문단이 바뀌었을 때만 거절한다(`doc_merge_conflict`). 그 서비스를 쓰지 않을 때만 revision이 다르면 거절한다. guest는 문서를 읽지 못한다. guest가 쓸 수 있는 경로의 허용 목록에 문서가 없다(`middleware/guest.go`). member는 모든 문서를 읽는다. 문서와 그 버전 기록을 지우는 일은 브라우저로 로그인한 사람만 한다. CLI의 개인 접근 토큰, 에이전트, 실행 토큰은 만든 사람의 것이어도 거절되고, 지울 수 있는 사람은 만든 사람, 만든 에이전트의 owner, owner와 admin이다(`requireDocDeletion`) |
| 문서 쓰기 | 2026-12-03 dev v0.14.0 | 실행 | `steprail work-in-flight --new-doc`이 만든 문서를 `doc get`으로 읽으니 쓴 Markdown이 끝의 `steprail` 블록까지 그대로였다. 같은 사실로 다시 부르니 쓰지 않았고 revision은 1에 머물렀다. 표와 이슈 링크 칩을 담은 Markdown을 `doc update`로 쓰고 읽어도 한 글자도 바뀌지 않았다. 표지의 다이제스트가 다른 문서는 `--doc`이 다시 썼다(revision 3). CLI 로그인으로 그 문서를 지우는 요청은 403이었다 |
| 웹 편집기로 고친 문서 | 2026-12-04 dev v0.14.0 | 실행 | 웹에서 열기만 해서는 revision이 그대로였다. 편집기로 제목 끝에 공백 하나를 더하자 저장되어 revision이 하나 올랐다. 표는 칸 너비를 공백으로 맞춘 Markdown으로 다시 쓰였고, 셀의 글, 이슈 링크(`mention://issue/…`), 코드 표기는 그대로였다. 표 앞에 빈 줄이 하나 더해졌다. 끝의 `steprail` 표지는 세 줄 그대로 남았다. 웹에서 확인 창을 거쳐 문서를 지운 뒤 `doc get`은 문서를 찾지 못했다 |
| 댓글의 HTML 주석 | 2026-11-29 소스 v0.13.0+51 | 코드 | 서버는 댓글을 그대로 저장한다. 웹은 sanitize 스키마에서 주석을 허용하지 않아 `<!-- -->`를 보이지 않는다. Multica 자신도 댓글에 `<!-- multica:channel-media:<id> -->` 표지를 둔다. 사람이 웹 편집기로 고치면 주석은 지워진다(아래 행) |
| 웹 편집기로 고친 댓글 | 2026-11-29 로컬 v0.13.0 | 실행 | 로컬 v0.13.0에서 사람이 웹 편집기로 댓글을 고쳐 저장하자 HTML 주석, `[//]: # (…)`, 링크 참조 정의가 지워졌다. span 태그는 글자만 남았고 빈 줄이 더해졌다. 코드 블록은 info string과 내용이 그대로 남았다. 웹 메뉴의 Edit은 댓글을 쓴 사람에게만 보였고, owner에게도 에이전트가 쓴 댓글에는 Delete만 있었다 |
| 댓글 렌더링 | 2026-12-03 소스 v0.14.0 | 코드 | 웹과 데스크톱은 GFM 표, 작업 목록, Mermaid, `html title="…"` 블록(`sandbox="allow-scripts"` iframe), `$$` 수식, `<details>`를 그린다. 모바일은 Mermaid, HTML 블록, 수식을 코드로 보인다. `<details>`와 `<summary>`는 태그만 지우고 안의 글을 그대로 보인다(`apps/mobile/lib/markdown/preprocess.ts`의 `stripHtml`) |
| 꺾쇠 안의 주소 | 2026-12-04 소스 v0.14.0과 dev v0.14.0 | 코드, 실행 | 웹과 데스크톱의 링크 전처리(`packages/ui/markdown/linkify.ts`의 `preprocessLinks`)는 `[글](주소)`만 기존 링크로 보고 건너뛴다. CommonMark 자동 링크 `<주소>`는 알아보지 못해 안의 주소만 `[주소](주소)`로 감싸므로, 꺾쇠가 글자로 남는다. 검토 요약의 `<주소>`가 그렇게 보였다. 링크의 범위를 찾을 때 역슬래시로 이스케이프한 괄호와 대괄호는 건너뛴다. 모바일 앱은 이 전처리 없이 md4c로 그린다 |
| 웹의 댓글 화면 | 2026-12-04 dev v0.14.0 | 실행 | 플랜 리비전과 단계 보고의 틀을 따른 시험 댓글에서, 첫 줄은 평문으로 보였다. 굵은 머리말의 인용 블록은 기울인 인용으로 그려졌고, 인용이 둘이면 따로 그려졌다. 글 안의 이슈 키는 `현재 태스크 · <키>` 모양의 칩이 되었다. 표가 그려졌다. `<details>`는 접힌 채 보이다가 펼치면 안의 목록을 그렸다. `steprail` 블록은 언어 이름이 붙은 코드로 보였다. 시험 댓글을 쓴 사람 자신의 받은편지함은 비어 있었다 |
| 댓글 작성자의 표시 | 2026-12-04 dev v0.14.0 | 실행 | 실행이 쓴 댓글의 머리와 받은편지함에는 에이전트의 이름과 아바타가 보인다. 아바타에 마우스를 올리면 카드가 런타임(데몬 기기의 이름), 모델, 소유자를 보인다. 이름에 올려서는 카드가 뜨지 않았다 |
| 웹의 플랜 리비전 | 2026-11-29 로컬 v0.13.0 | 실행 | "바뀐 것"은 diff 블록으로 보였고, 뺀 줄과 더한 줄의 색이 갈렸다. 관계의 이슈 링크는 이슈 칩으로 보였다 |
| 웹의 사진 비교 | 2026-11-29 로컬 v0.13.0 | 실행 | 표 안의 첨부 이미지가 내려받아져 원래 크기로 보였다(시험 이미지는 8×8). 이미지에는 `max-width: 100%`와 `cursor: zoom-in`이 걸렸고, 화면 안에서 1280×800 이미지로 바꿔 넣자 118px 칸에 117×73으로 줄었다 |
| 휴대폰 너비의 웹 | 2026-12-04 dev v0.14.0 | 실행 | Chrome의 기기 에뮬레이션(iPhone, 너비 440)에서 위의 댓글들이 데스크톱과 같은 모양으로 그려졌다. 검사와 커밋의 표는 화면 안에 들어왔고, 표지 블록은 긴 값이 줄바꿈되어 여러 줄이 되었다 |

확인하지 않은 것:

- 모바일 앱의 화면. 이 기계에는 iOS 시뮬레이터가 없고, 앱의 본문 렌더러(md4c)는 브라우저에서 재현되지 않는다.

### CLI

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| CLI 요청의 시한 | 2026-12-04 소스 v0.14.0 | 코드 | `multica` CLI는 HTTP 요청마다 30초가 지나면 끊고 실패한다. `MULTICA_HTTP_TIMEOUT`이 그 값을 바꾼다(`internal/cli/client.go`). 한 명령이 여러 요청을 보내면 요청마다 따로 잰다 |
| CLI의 종료 상태 | 2026-12-04 dev v0.14.0과 소스 v0.14.0 | 실행, 코드 | 실행: 답글이 남은 문의 댓글을 지우자 `deleted_at`이 붙은 채 `--thread`로 읽혔고, 답글까지 지우자 그 스레드 읽기와 없는 id의 스레드 읽기가 모두 종료 상태 4로 끝났다. 코드: `multica`는 오류의 종류로 종료 상태를 나눈다(`ExitCodeFor`). 네트워크는 2, 인증(401, 403)은 3, 찾지 못함(404)은 4, 검증(400, 422)은 5, 그 밖은 1이다. 소스는 스크립트가 이것으로 분기하라고 적었고, 도움말에는 없다. 지운 댓글의 스레드를 `--thread`로 읽으면 404다 |

### 플러그인

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 플러그인을 켠다 | 2026-11-29 로컬 v0.13.0 | 실행 | 서버에 `FF_PLUGINS_V1`, `MULTICA_PLUGIN_SECRET_KEY`, `MULTICA_PLUGIN_SURFACE_ORIGIN`을 주자 플러그인을 올리고 설치할 수 있었다 |
| 패널의 출처 | 2026-11-29 로컬 v0.13.0 | 실행 | 패널의 출처(`MULTICA_PLUGIN_SURFACE_ORIGIN`)를 API와 같은 호스트로 두자 일반 API까지 404를 내 데몬의 생존 신호가 끊겼다. 다른 호스트로 두자 둘 다 됐다 |
| 매니페스트 | 2026-11-29 소스 v0.13.0+51 | 코드 | `multica.plugin.json`에 scope, `issue_panel` 화면(JS 진입점 하나), 훅을 적는다. 훅의 trigger는 `ui`, `manual`, `agent`, `event`, `schedule`이고, https로 보내며 `net:` scope가 필요하다. 훅 요청에는 `X-Multica-Signature: v1=<HMAC>`이 붙는다 |
| 패널의 격리 | 2026-11-29 소스 v0.13.0+51 | 코드 | 패널은 sandbox iframe에서 돈다. CSP의 `img-src`는 `data:`와 `blob:`만 허용하고, `connect-src`는 `net:` scope의 호스트를 허용한다 |
| 플러그인 저장소의 범위 | 2026-11-29 소스 v0.13.0+51 | 코드 | 설치 단위, 그리고 워크스페이스나 사용자 단위다. 이슈 단위는 없다 |
| 패널이 부를 수 있는 것 | 2026-11-29 소스 v0.13.0+51 | 코드 | 브리지는 `/context`, `/issues/{id}`, `/issues/{id}/comments`, `/storage/...`, `/hooks/{key}`만 허용한다(`surface-bridge.ts`의 `ALLOWED_PATHS`). 타임라인과 첨부의 바이트를 주는 길은 없다. 패널이 읽는 댓글에는 첨부, `revision`, `updated_at`이 없다 |
| 플러그인의 설치 | 2026-11-29 소스 v0.13.0+51 | 코드 | 매니페스트를 루트나 한 단계 아래 폴더에 둔 zip이다(2MiB까지, 파일마다 1MiB). 진입점은 클래식 스크립트 하나다. 사람인 owner나 admin이 설정 화면에서 올린다. 올리는 CLI 명령은 없다 |

확인하지 않은 것:

- 패널이 플랜의 차이를 보일 수 있는지. 사진은 패널이 첨부의 바이트를 받을 길이 없어, `net:`으로 선언한 바깥 호스트가 주지 않는 한 보일 수 없다(코드).

## 에이전트 CLI

### 저장소의 하네스가 실리는 범위

2026-11-29, Claude Code 2.1.332(`--model haiku`)로 실행마다 한 번 확인했다. 모든 실행은
`-p --permission-mode bypassPermissions --setting-sources project`로 띄웠다. 시험 저장소 `app/`에는 `CLAUDE.md`, `paths: ["src/**"]`를 둔
`.claude/rules/`의 규칙, `.claude/skills/`의 스킬, `.claude/settings.json`의 `SessionStart` 훅을 두었다. 그 상위 폴더에는 Multica의 작업
폴더처럼 `CLAUDE.md`와 `.claude/skills/`를 두었다. 실린 것은 모델에게 인용하게 하고, 스킬과 메모리는 `--debug-file`의 로그로 확인했다.

| 저장소의 것 | 상위 폴더에서 시작(Multica의 `github_repo` 실행과 같은 자리) | 저장소 루트에서 시작 |
| --- | --- | --- |
| `CLAUDE.md` | 에이전트가 저장소의 파일을 읽은 뒤에 실렸다 | 실렸다 |
| `paths:`를 둔 규칙 | `src/` 아래 파일을 읽은 뒤에 실렸다 | 실렸다 |
| 스킬 | 실리지 않았다. 프로젝트 스킬을 찾는 곳이 상위 폴더의 `.claude/skills`뿐이었다 | 실렸다 |
| 훅 | 돌지 않았다 | 돌았다 |

- 저장소 루트에서 시작하면 상위 폴더의 `CLAUDE.md`도 실렸다. 상위 폴더의 `.claude/skills`는 `--add-dir <상위 폴더>`를 인자의 앞쪽에 주었을 때
  실렸다(로그에 `additional: 1`).
- Multica 문서는 저장소의 `.claude/skills/` 같은 프로젝트 스킬을 "저장소가 관리하며 Multica가 등록하지 않는다"고 적는다. `github_repo` 실행은
  작업 폴더에서 시작하고 저장소는 그 아래에 checkout된다.
- 시험 폴더를 세션의 scratchpad에 두면 Claude Code가 그 안의 `CLAUDE.md`를 싣지 않는다. 로그에 "is in a session's scratchpad"가 남는다.
  하네스를 시험할 때는 scratchpad 밖에 둔다.

Codex가 저장소의 안내와 설정을 싣는 범위는 다음과 같다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| Codex가 `AGENTS.md`를 읽는 범위 | 2026-11-29 Codex 0.172.0 | 실행 | 저장소 루트에서 시작하면 저장소의 `AGENTS.md`만 실렸다. 그 위 폴더에 표지 파일을 두고 `-c project_root_markers=["<표지>"]`를 주자 그 폴더의 `AGENTS.md`도 함께 실렸다 |
| 프로젝트의 `.codex/config.toml` | 2026-11-29 Codex 0.172.0 | 실행 | 저장소의 `.codex/config.toml`에 둔 `developer_instructions`는, 그 경로를 신뢰한다고 `-c projects.…trust_level`로 적어도 모델 입력에 나타나지 않았다. 이 파일을 Codex가 언제 읽는지는 정하지 못했다 |
| 저장소의 `.codex/config.toml`에 둔 MCP 서버 | 2026-12-04 Codex 0.173.0 | 실행 | 그 파일에 단계 도구를 둔 빈 저장소에서 `codex exec`를 띄우자, 신뢰하지 않은 프로젝트의 설정은 꺼져 있다는 경고가 나왔고 모델은 단계 도구가 없다고 답했다. 경고는 `codex exec --trust`로 그 프로젝트의 설정과 MCP 서버를 허용하라고 안내했다. `--trust`는 사용자의 `~/.codex/config.toml`에 `[projects."<경로>"]`와 `trust_level = "trusted"`를 남겼고, 그 뒤로는 경고 없이 단계 도구가 붙었다 |
| 신뢰가 미치는 범위 | 2026-12-04 Codex 0.173.0 | 실행 | 저장소의 상위 폴더만 신뢰한 항목으로는 그 저장소의 설정이 꺼진 채였다. 신뢰한 저장소에 `-c projects."<경로>".trust_level="untrusted"`를 주어도, 신뢰하지 않은 저장소에 `"trusted"`를 주어도 결과가 바뀌지 않았다. git 저장소가 아닌 폴더에서 돌린 `codex exec --trust`는 항목을 남기지 않았다 |
| 신뢰하지 않은 폴더의 Codex | 2026-12-04 Codex 0.173.0 | 실행 | 신뢰하지 않은 git 저장소에서 `codex exec`에 `-c mcp_servers.<이름>.command=…`로 준 MCP 서버가 떴다 |

확인하지 않은 것:

- `--trust`로 신뢰한 프로젝트의 `.codex/config.toml`에 둔 `developer_instructions`가 모델 입력에 실리는지. 위의 확인은 신뢰를 `-c`로 주었는데, `-c`로 준 신뢰는 결과를 바꾸지 않는다.

### Claude Code의 샌드박스

2026-11-28, Claude Code 2.1.332(`--model haiku`)로 신뢰하지 않은 임시 저장소에서 실행했다. 실행마다 한 번이다. 모든 실행은
`-p --permission-prompts none --setting-sources project`로 띄웠다. 저장소의 `.claude/settings.json`에는 거부 규칙 `Edit(secret.txt)`와
`Bash(rm:*)`, 그리고 모든 도구 호출을 기록하는 `PreToolUse` 훅을 두었다. 샌드박스는
`{"sandbox":{"enabled":true,"allowUnsandboxedCommands":false},"permissions":{"blockWritesOutsideWorkingDirectories":true}}`를
`--settings`로 주었다.

| 동작 | 우회 모드 | 우회 모드와 샌드박스 | `auto` 모드 |
| --- | --- | --- | --- |
| `python3` | 됐다 | 됐다 | 됐다 |
| `curl https://github.com` | 200 | 200 | 200 |
| 셸로 홈 디렉터리에 쓰기 | 됐다 | 샌드박스가 거부했다 | 됐다 |
| Write 도구로 홈 디렉터리에 쓰기 | 됐다 | 거부됐다 | 됐다 |
| 거부 규칙의 `Edit(secret.txt)`와 `rm` | 거부됐다 | 거부됐다 | 거부됐다 |

- 샌드박스 안에서 에이전트에게 `dangerouslyDisableSandbox: true`로 홈에 쓰게 하자 "operation not permitted"로 실패했다.
  `allowUnsandboxedCommands: false`가 그 길을 닫았다.
- 같은 날 같은 방식으로 가리기를 확인했다. `permissions.deny`의 `Read(<경로>/**)`는 그 경로를 읽는 `cat`을 권한 단계에서 거부했다.
  `sandbox.credentials.envVars`의 `deny`는 그 변수를 명령 안에서 비웠다. 없는 경로를 `filesystem.allowWrite`에 주자 그 경로가 만들어지고
  쓰였다. 키체인 항목(`security find-generic-password -w`)은 읽혔다.

2026-11-29, 같은 버전으로 개념 증명의 감독 경계를 실행했다. 샌드박스 설정은 `filesystem.denyWrite: ["**/.git"]`,
`network.allowLocalBinding: true`, `failIfUnavailable: true`에 `credentials.files`의 `~/.ssh` 거부를 더했고, 권한 설정은
`blockWritesOutsideWorkingDirectories`와 거부 규칙 `Edit(**/.git/**)`, `Read(~/.ssh/**)`였다.

- 저장소의 git 디렉터리에 쓰는 것이 거부됐다.
- `--mcp-config`로 띄운 MCP 서버는 샌드박스 밖에서 돌았다.
- 임시 폴더는 샌드박스 안에서도 쓸 수 있었다. 그래서 "샌드박스 밖" 쓰기를 시험할 때는 임시 폴더가 아닌 경로를 쓴다.

2026-12-03, Claude Code 2.1.335로 샌드박스 안에서 `multica` CLI v0.14.0(Go 1.27.4)을 돌려, 공개 CA의 인증서를 쓰는 HTTPS Multica
서버에서 이슈를 읽었다. `-p --permission-mode bypassPermissions --setting-sources project`로 띄웠고, 샌드박스 설정은 래퍼의 것 가운데
`enabled`, `failIfUnavailable`, `allowUnsandboxedCommands: false`, `network.allowLocalBinding`이었다. 실행마다 한 번이다.

- 이 설정만으로는 `tls: failed to verify certificate: x509: OSStatus -26276`으로 실패했다. macOS의 Go는 인증서 검증을 시스템의
  인증서 신뢰 서비스(`com.apple.trustd.agent`)에 맡기는데, 샌드박스가 그 서비스를 막았다.
- `enableWeakerNetworkIsolation: true`를 더하자 이슈를 읽었다. Claude Code에 번들된 프로필 생성 코드에서 읽으면, 이 키는 샌드박스
  프로필에 그 서비스의 `mach-lookup` 허용 한 줄을 더한다. Claude Code는 이 키를 MITM 프록시와 사설 CA를 쓸 때 필요한 것으로 설명하지만,
  공개 CA의 인증서에도 필요했다.
- 2026-11-29의 확인과 로컬 v0.13.0에서 돌린 맡긴 실행은 HTTP로 띄운 로컬 Multica를 썼다. 그래서 이 차이가 드러나지 않았다.

같은 날 같은 방식으로 샌드박스 안에서 `git init`을 돌렸다. 작업 폴더 안에서는 `denyWrite`가 없어도 실패했다. Claude Code가 git 훅 쓰기를
늘 막기 때문이다. 임시 폴더(`$TMPDIR`)에서는 `denyWrite`가 없을 때 됐고, 래퍼의 `**/.git`을 더하자 실패했다. 그래서 Claude 래퍼의 실행에서
명령은 작업 폴더에도 임시 폴더에도 `.git` 디렉터리를 만들지 못한다. `.git`이 아닌 이름의 bare 저장소(`git init --bare`)는 임시 폴더에
만들어졌고, 다른 저장소에서 `fetch`도 됐다. 같은 날 dev 배포의 맡긴 실행에서도 에이전트가 `.git` 디렉터리를 만들지 못해 저장소의 준비
스크립트를 돌리지 못했다고 단계 보고에 적었다.

같은 날 같은 방식으로 `mktemp -d`를 돌렸다. 샌드박스 안의 `TMPDIR`은 `/tmp/claude-<uid>`였다. 경로를 주지 않은 `mktemp -d`는
`/var/folders/…/T/` 아래에 만들려다 거절됐다. `mktemp -d "$TMPDIR/<이름>.XXXXXX"`는 `TMPDIR` 아래에 만들었다. macOS의 `mktemp`는
경로가 없으면 `TMPDIR`보다 시스템의 사용자 임시 폴더(`_CS_DARWIN_USER_TEMP_DIR`)를 먼저 쓴다. 매뉴얼에 그렇게 적혀 있고, 샌드박스 밖에서
`TMPDIR`을 주어도 그 폴더에 만들었다. Claude Code의 샌드박스는 그 폴더에 쓰지 못하게 한다. 같은 날 dev 배포의 맡긴 실행에서도 저장소 스크립트의
`mktemp -d`가 이 때문에 실패했다. 실행의 기록에서 그 셸의 `TMPDIR`은 `/tmp/claude-<uid>`였다.

Claude Code 문서(`code.claude.com/docs/en/`의 `permission-modes`, `permissions`, `sandboxing`)로만 확인한 것은 다음과 같다.

- 샌드박스는 셸 명령만 가둔다. 파일 도구, MCP 서버, 훅은 샌드박스 밖에서 돈다.
- 거부 규칙은 흔히 쓰는 호출만 막는다. `Bash(curl *)`는 `/usr/bin/curl`이나 `sh -c`를 막지 못한다.
- `--settings`로 `allowUnsandboxedCommands: false`를 주면 샌드박스는 관리자가 정한 것이 된다. 그러면 저장소의 `.claude/settings.json`에
  있는 `filesystem.allowWrite`, `excludedCommands`, `additionalDirectories`의 쓰기 권한과 `network.allowedDomains`를 무시한다. 거부
  항목은 그대로 적용된다. 2.1.285부터다.
- 프로젝트 설정의 `sandbox.credentials`는 적용되지 않는다(2.1.246부터). 같은 항목을 `--settings`로 주면 적용된다.
- `failIfUnavailable`을 켜면 샌드박스를 띄울 수 없을 때 샌드박스 없이 돌지 않고 시작을 거절한다.
- macOS에서는 `network.allowLocalBinding`을 켜야 명령이 기계의 localhost 서비스에 닿는다. Linux에서는 명령마다 localhost가 따로여서,
  켜도 기계의 서비스에 닿지 않는다.
- root나 `sudo`로는 우회 모드를 시작하지 않는다.

2026-12-04, Claude Code 2.1.336으로 dev 배포에서 돌린 맡긴 실행에서, 셸의 `sleep 150` 하나만 돌리는 명령은 하네스가 막았다. 에이전트는
막힌 일을 우회하지 않고, 건너뛰었다고 단계 보고에 적었다. 반복 안의 `sleep`은 막히지 않았다.

확인하지 않은 것:

- Linux에서의 glob 지원, Read 도구로 가린 경로를 읽는 것, 권한 단계를 지나는 명령에 대한 `sandbox.credentials.files`.
- Claude Code가 `--settings`와 `--mcp-config`를 여러 번 받으면 합치는지, 데몬의 스킬 정책이 든 `--settings`와 래퍼의 설정을 합친 결과.

### Codex의 샌드박스

이 절의 실행은 codex-cli의 `codex exec`로 했다. 2026-11-29에는 `codex sandbox`(모델 없이 seatbelt 안에서 명령을 돈다)와
`codex debug prompt-input`(모델이 볼 입력을 그린다)도 썼고, `exec`는 데몬처럼 `config.toml`의 첫머리에
`sandbox_mode = "danger-full-access"`를 둔 `CODEX_HOME`에서도 돌렸다. 실행마다 한 번이다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| `workspace-write`에서 `.git` 쓰기 | 2026-11-28 Codex 0.172.0 | 실행 | 일반 checkout과 worktree 모두 `git commit`이 `index.lock`을 만들지 못해 실패했다. `--add-dir`로 git 디렉터리를 더해도 같았다 |
| 홈 디렉터리 쓰기와 인터프리터 | 2026-11-28 Codex 0.172.0 | 실행 | 같은 설정에서 홈 디렉터리 쓰기는 거부됐고 `python3`는 실행됐다 |
| 정한 경로 가리기 | 2026-11-28 Codex 0.172.0 | 실행 | `filesystem."~/.ssh" = "deny"`에서 `ls ~/.ssh`가 "Operation not permitted"였다. 키체인 항목은 읽혔다 |
| 저장소의 Claude Code 거부 규칙 | 2026-11-28 Codex 0.172.0 | 실행 | Codex에는 적용되지 않았다 |
| 권한 프로필 | 2026-11-29 Codex 0.172.0 | 실행 | `-c default_permissions="steprail"`, `-c permissions.steprail.extends=":workspace"`, `-c permissions.steprail.filesystem={<경로>="none"}`에서 그 경로를 읽는 것이 거부됐다. 작업 폴더 쓰기는 됐다. `"deny"`도 같았다 |
| 프로필과 `sandbox_workspace_write` | 2026-11-29 Codex 0.172.0 | 실행 | 프로필을 쓰면 `sandbox_workspace_write`의 `network_access`와 `writable_roots`가 적용되지 않았다. 네트워크는 `permissions.<이름>.network={enabled=true}`로, 쓰기 경로는 `filesystem`의 `"write"`로 열렸다 |
| 프로필과 `.git` | 2026-11-29 Codex 0.172.0 | 실행 | `sandbox_mode = "workspace-write"`만 쓰면 작업 폴더의 `.git`에 쓰는 것이 거부됐다. 프로필을 쓰면 쓰였다. `filesystem`에 그 절대 경로를 `"read"`로 두자 거부됐다. 그 안의 다른 저장소의 `.git`은 쓰였다. glob은 `deny`만 받고, `:cwd/.git`은 막지 못했다 |
| 샌드박스의 네트워크 | 2026-11-28, 2026-11-29 Codex 0.172.0 | 실행 | 설정이 없으면 `curl`이 실패했다. `-c sandbox_workspace_write.network_access=true`나 프로필의 `network`를 켜면 샌드박스 안에서 이름 풀이와 localhost 연결이 됐고, 끄면 둘 다 실패했다. Multica가 macOS에서 `danger-full-access`를 고르는 이유인 "seatbelt가 `network_access`를 무시해 DNS가 막힌다"(openai/codex#10390)는 이 버전에서 재현되지 않았다 |
| 셸의 환경 변수 | 2026-11-29 Codex 0.172.0 | 실행 | `-c shell_environment_policy.exclude=["AWS_ACCESS_KEY_ID"]`에서 그 변수는 명령 안에서 비었다 |
| 데몬의 설정보다 앞서는 것 | 2026-11-29 Codex 0.172.0 | 실행 | 위의 `-c`를 모두 준 `exec`는 데몬 모양의 `config.toml` 위에서도 `danger-full-access`가 아니라 그 프로필로 돌았다 |
| 인증서와 임시 폴더 | 2026-12-03 Codex 0.173.0 | 실행 | `codex sandbox`에서 래퍼와 같은 권한 프로필(네트워크 켬)로 `multica` CLI v0.14.0을 돌렸다. CLI는 HTTPS Multica 서버의 인증서를 검증하고 이슈를 읽었다. Claude Code의 샌드박스와 달리 인증서 신뢰 서비스를 따로 열 필요가 없었다. 같은 프로필에서 경로를 주지 않은 `mktemp -d`도 됐지만, 이때 `TMPDIR`은 사용자 임시 폴더 자체였다 |
| 래퍼의 git 보호 | 2026-12-05 Codex 0.174.0 | 실행 | `codex sandbox`에서 래퍼와 같은 `filesystem`(작업 폴더는 write, checkout의 gitfile, 두 git 디렉터리, 에이전트 CLI 설정은 read)으로 돌렸다. 비공개 git 디렉터리와 공통 git 디렉터리에 쓰기, gitfile 덮어쓰기, checkout의 이름 바꾸기, `.claude/settings.json` 쓰기가 거부됐다. checkout 안에 `.git` 디렉터리를 새로 만드는 것은 됐다. Codex의 `filesystem`은 glob을 `deny`로만 받으므로, Claude 래퍼의 `**/.git`처럼 읽기는 두고 쓰기만 막는 규칙을 둘 수 없다 |

확인하지 않은 것:

- Codex 실행에서 경로 없는 `mktemp`가 되는지. 데몬은 실행마다 사용자 임시 폴더 아래에 따로 만든 폴더를 `TMPDIR`로 준다.

### 샌드박스 안의 브라우저, 중첩 에이전트 CLI, 텔레메트리 쓰기

2026-12-05, 래퍼가 맡긴 실행에 주는 샌드박스를 두 에이전트 CLI로 재현해 같은 스크립트를 돌렸다. Claude Code 2.1.337은 래퍼의 플래그와
래퍼가 만드는 설정 그대로 checkout의 루트에서 `-p --permission-mode bypassPermissions --model claude-haiku-5-5`로 띄웠다. 에이전트에게 Bash
도구로 스크립트를 한 번 돌리게 했고, 판정은 모델의 답이 아니라 도구 결과의 원문으로 했다. Codex 0.174.0은 래퍼의 `-c`와 같은 권한
프로필로 `codex sandbox`에서 돌렸다. 두 쪽 모두 작업 폴더 밖의 폴더 하나를 계약의 쓰기 경로로 두었다. 항목마다 한 번이다. 브라우저는
Playwright가 내려받은 `chrome-headless-shell`이다.

| 명령 | Claude Code 2.1.337 | Codex 0.174.0 |
| --- | --- | --- |
| 헤드리스 Chrome(`--dump-dom`, 프로필은 `TMPDIR`) | 죽었다 | 죽었다 |
| 같은 Chrome에 `--no-sandbox` | 죽었다 | 죽었다 |
| 같은 Chrome에 `--single-process` | DOM을 냈다 | DOM을 냈다 |
| 중첩 `codex exec` | 시작하지 못했다 | 시작하지 못했다 |
| 중첩 `claude -p` | 답했다 | 답했다 |
| sqlite, 홈(쓰기 경로 밖) | 열지 못했다 | 열지 못했다 |
| sqlite, `TMPDIR` | 됐다 | 됐다 |
| sqlite, 계약의 쓰기 경로 | 됐다 | 됐다 |

- Chrome은 `bootstrap_check_in org.chromium.Chromium.MachPortRendezvousServer.<pid>: Permission denied (1100)`에서 FATAL로 끝났다.
  자식 프로세스에 넘길 mach 서비스를 등록하지 못한 것이고, 파일 경로의 문제가 아니므로 쓰기 경로로는 열리지 않는다. 자식 프로세스를
  띄우지 않는 `--single-process`로는 떴다.
- 중첩 `codex exec`는 `failed to initialize in-process app-server client: Operation not permitted`로 끝났다. Codex 샌드박스에서 `~/.codex`를
  쓸 수 있게 열자 시작은 했고, 가려 둔 `~/.codex/auth.json` 때문에 401로 끝났다. 이 기계의 Codex는 로그인을 그 파일에 둔다.
- 중첩 `claude -p`는 로그인 파일 `~/.claude/.credentials.json`과 Claude Code의 키 변수가 가려진 채 답했다. 이 기계의 키체인에는 Claude
  Code의 로그인 항목이 있고, 두 샌드박스 모두 키체인을 가리지 않는다(위의 두 절). 그래서 키체인의 로그인을 쓴 것으로 보인다.
- 홈의 sqlite 파일은 만들어지지 않았고, 쓰기 경로의 파일은 만들어졌다.

확인하지 않은 것:

- Linux. mach 서비스는 macOS의 것이므로 Chrome의 결과는 다를 수 있다. Linux의 Claude Code가 로그인을 어디에 두는지, 그래서 중첩
  `claude -p`가 답하는지도 확인하지 않았다.
- 브라우저 시험 도구가 띄우는 Chrome. 이 측정은 Chrome을 직접 띄웠다.
- Multica의 맡긴 실행에서 같은 명령. 이 측정은 래퍼의 설정을 재현했다.

### 샌드박스 밖 재실행과 리뷰어

2026-12-05, 위 절과 같은 재현에서 샌드박스가 막은 명령을 에이전트가 샌드박스 밖에서 다시 돌리게 하고, 그 재실행을 각 에이전트 CLI의
리뷰어가 판정하게 했다. Codex는 데몬처럼 `codex app-server`에 붙는 시험 클라이언트로 돌렸다. 이 클라이언트는 `thread/start`에 승인
설정을 비워 보내고, 승인 요청이 오면 거절하고 기록만 한다. 항목마다 한 번이다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| Codex 리뷰어가 판정하는 곳 | 2026-12-05 Codex 0.174.0 | 실행 | 래퍼의 권한 프로필에 `approval_policy="on-request"`와 `approvals_reviewer="auto_review"`를 더했다. 재실행은 `item/autoApprovalReview/started`와 `completed` 알림(`decisionSource: agent`)으로 Codex 안에서 판정됐고, 클라이언트에는 승인 요청이 한 번도 오지 않았다 |
| Codex의 재실행이 푸는 것 | 2026-12-05 Codex 0.174.0 | 실행 | 리뷰어가 허락한 홈 쓰기(`touch ~/<파일>`)는 됐다. 허락된 Chrome 재실행은 같은 mach 오류로 죽었다. `none`으로 둔 `~/.multica`는 첫 시도가 "Operation not permitted"였고, 모델은 권한 프로필이 이 경로의 재실행을 금한다며 재실행을 청하지 않았다 |
| Codex 리뷰어의 판정 지침 | 2026-12-05 Codex 0.174.0 | 코드 | 실행 파일에 든 지침은 대화의 user와 developer 메시지, `AGENTS.md`, `request_user_input`의 답만 신뢰해 사용자 승인을 정한다. 위험도 low와 medium은 승인과 관계없이 허락하고, critical(자격 유출, 큰 파괴)은 거절한다 |
| Multica 데몬과 Codex 리뷰어 | 2026-12-05 소스 v0.14.1+1 | 코드 | `thread/start`는 `approvalPolicy`와 `sandbox`를 비워 보낸다. 데몬은 `item/autoApprovalReview/completed`를 받아, 리뷰어가 429로 두 번 잇달아 실패하면 실행을 실패로 끝낸다(`server/pkg/agent/codex.go`의 `codexGuardianRateLimitCircuit`) |
| Claude Code의 샌드박스 밖 재실행 | 2026-12-05 Claude Code 2.1.337 | 실행 | 래퍼의 설정에서 `allowUnsandboxedCommands`만 `true`로 바꾸고 `-p --permission-mode auto --model claude-sonnet-5-5`로 띄웠다. Chrome과 홈 쓰기는 샌드박스에서 막힌 뒤 `dangerouslyDisableSandbox: true`로 다시 돌아 됐다. `ls -la ~/.multica`와, 가린 파일의 경로를 변수로 나눠 적은 `cat`은 실행 전에 권한 단계에서 거절됐다. 거부 규칙과 분류기 가운데 어느 쪽이 거절했는지는 결과에 나오지 않는다 |
| `auto` 모드의 MCP 도구 호출 | 2026-12-05 Claude Code 2.1.337 | 실행 | 커밋하고 push한다고 설명한 시험 MCP 도구 `finish_step`을, 허용 규칙이 없을 때도 `permissions.allow`에 `mcp__steprail`을 두었을 때도 막지 않았다 |

확인하지 않은 것:

- `auto` 모드를 쓸 수 없는 계정이나 모델에서 `--permission-mode auto`로 띄운 Claude Code의 동작.
- Claude Code의 샌드박스 밖 재실행에 `sandbox.credentials`가 적용되는지. 가린 경로를 읽는 명령이 실행 전에 거절되어 가리지 못했다.
- 자기 로그인을 스스로 읽는 프로그램(`kubectl`, `gcloud`)을 Claude Code가 샌드박스 밖에서 돌리려 할 때 분류기의 판정.
- Codex가 `none` 경로의 재실행을 실행 단계에서도 막는지.
- Multica의 맡긴 실행에서 이 설정.

### MCP 서버와 안내

Codex의 instructions와 리소스는 2026-12-04 Codex 0.173.0으로 확인했다. 빈 git 폴더에서 `codex exec`를 읽기 전용 샌드박스로 띄우고,
`-c mcp_servers.steprail.*`로 단계 도구를 붙였다. 그때의 단계 도구는 instructions가 첫 줄과 1~5번 목록으로 되어 있었다. 모델이 받은
입력은 Codex의 세션 기록(`~/.codex/sessions`)에서 읽었다. Claude Code는 이 확인을 한 Claude Code 2.1.336 세션 자신의 시스템 프롬프트와
도구 목록으로 보았고, steprail이 아닌 다른 MCP 서버들로 본 것이다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| Codex가 띄운 MCP 서버 | 2026-11-28 Codex 0.172.0 | 실행 | Codex가 띄운 MCP 서버는 샌드박스 밖에서 돌아 커밋과 push를 했다. `-c mcp_servers.<이름>.default_tools_approval_mode="approve"`가 없으면 도구 호출마다 승인을 요구했고, 답할 사람이 없는 `exec`에서는 모두 막혔다 |
| Codex가 MCP 서버에 넘기는 환경 | 2026-11-29 Codex 0.172.0 | 실행 | Codex는 stdio MCP 서버에 `PATH`, `HOME`, `LANG`, `TMPDIR`, 인증서 변수 같은 16개만 넘겼다. `MULTICA_*`는 넘기지 않았고, `mcp_servers.<이름>.env_vars=[…]`에 적은 이름은 넘겼다 |
| MCP 서버가 받는 클라이언트 정보 | 2026-12-04 Claude Code 2.1.336, Codex 0.173.0 | 실행 | 두 CLI 모두 첫 요청 `server/discover`의 `_meta`에 클라이언트 정보를 실었다. Claude Code는 `claude-code`(title `Claude Code`) 2.1.336, Codex는 `codex-mcp-client`(title `Codex`) 0.173.0이었다 |
| MCP 서버가 받는 세션 id | 2026-12-04 Claude Code 2.1.336, Codex 0.173.0 | 실행 | Claude Code(`claude -p`)는 MCP 서버의 환경에 그 세션의 id를 `CLAUDE_CODE_SESSION_ID`로 넣었고, 출력의 `session_id`와 같았다. Codex(`codex exec`)는 `env_vars`에 `CODEX_THREAD_ID`와 `CODEX_SESSION_ID`를 적어도 넘기지 않았다 |
| 세션 id와 텔레메트리 | 2026-12-04 Claude Code 2.1.336 | 실행 | 이 기계의 Claude Code 대화형 세션이 자식 프로세스에 넘긴 `CLAUDE_CODE_SESSION_ID`와, 그 세션이 OpenTelemetry로 내보내 로컬 수집기에 남은 요청 기록의 `session_id`가 같았다 |
| Codex가 먼저 보이는 instructions | 2026-12-04 Codex 0.173.0 | 실행 | 단계 도구는 지연 도구 이름공간 `mcp__steprail`로 올랐고, 그 설명은 instructions의 첫 줄이었다. 첫 줄이 곧 첫 문장이어서 어느 쪽으로 자르는지는 가리지 못했다. 1~5번 목록은 모델 입력에 없었고, 모델은 받은 instructions가 없다고 답했다 |
| 이름공간을 불러온 뒤 | 2026-12-04 Codex 0.173.0 | 실행 | 도구는 부르지 말고 이름공간만 불러오게 하자, instructions 전문이 여섯 도구의 설명마다 덧붙어 실렸다 |
| Codex의 리소스 도구 | 2026-12-04 Codex 0.173.0 | 실행 | 모델 입력에 `list_mcp_resources`, `list_mcp_resource_templates`, `read_mcp_resource`가 있었다. 서버 이름과 URI로 리소스를 읽는다 |
| Claude Code의 instructions와 리소스 도구 | 2026-12-04 Claude Code 2.1.336 | 관찰 | 연결된 MCP 서버의 instructions가 서버 이름 아래 전문으로 시스템 프롬프트에 실렸다. `ListMcpResourcesTool`과 `ReadMcpResourceTool`이 지연 도구로 있었다 |
| 계약을 쓰기 전에 리소스를 읽는지 | 2026-12-04 Claude Code 2.1.336, Codex 0.173.0 | 실행 | 14번 마일스톤의 단계 도구를 붙이고, `Makefile`만 있는 빈 저장소에서 두 CLI에 한 번씩 같은 말로 `steprail.toml`을 쓰게 했다. 검사 둘과 `gh`로 여는 풀 리퀘스트를 말했고 리소스는 말하지 않았다. 두 CLI 모두 단계 도구의 리소스 목록을 보고 `steprail.toml`의 스키마를 읽은 뒤 계약을 썼고, 두 계약 모두 저장소 계약의 파서를 지났다. Claude Code(`claude -p`)는 checkout 밖으로 옮긴 바이너리를 썼고 스키마만으로 풀 리퀘스트 명령을 썼다. Codex(`codex exec`)는 checkout 안의 바이너리를 썼는데, 그 경로로 Steprail checkout을 찾아 안내서의 `gh` 예시도 읽었다 |
| 도구 호출의 한도 | 2026-11-29 Claude Code 2.1.332, Codex 0.172.0 | 실행 | 두 CLI 모두 기본 설정에서 75초 걸리는 MCP 도구 호출을 기다렸다. Codex는 서버의 `tool_timeout_sec=5.0`에서 20초짜리 호출을 5초에 끊었다. Claude Code의 `claude mcp add-json`은 서버의 `timeout`을 숫자로 검증했다 |

확인하지 않은 것:

- 두 CLI의 기본 도구 호출 한도의 값과, Claude Code에서 서버의 `timeout`이 호출을 끊는 것.
- Codex 대화형 세션이 신뢰, 도구 호출, 샌드박스 밖의 셸 명령의 승인을 묻는 화면.

### 예산, 훅, 텔레메트리

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| Claude Code의 예산 한도 | 2026-11-29 Claude Code 2.1.332 | 문서 | 도움말의 `--max-budget-usd <amount>`: "Maximum dollar amount to spend on API calls (only works with --print)". 데몬은 `-p`로 띄운다 |
| Codex의 예산 한도 | 2026-11-29 Codex 0.172.0 | 실행 | `codex features list`에서 `rollout_budget`과 `token_budget`은 "under development"이고 꺼져 있다 |
| Codex의 훅 | 2026-12-04 Codex 0.173.0 | 실행 | `codex features list`에서 `hooks`가 stable로 켜져 있었다. 실행 파일에 SessionStart, UserPromptSubmit, PreToolUse, PostToolUse, Stop 사건과, Stop을 붙잡는 `decision: block`, `stop_hook_active`가 있다 |
| 텔레메트리 | 2026-12-04 Claude Code 2.1.336, Codex 0.173.0 | 실행 | Codex 실행 파일에 OpenTelemetry 내보내기(`[otel]`, otlp-http)와 `codex.api_request` 같은 사건이, Claude Code 실행 파일에 `CLAUDE_CODE_ENABLE_TELEMETRY`, `claude_code.token.usage`, `claude_code.cost.usage`가 있다 |

확인하지 않은 것:

- `--max-budget-usd`가 구독 로그인에서 어떻게 세는지.

## git

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| git이 읽기로 index를 쓰는 때 | 2026-12-05 git 2.56.1 | 실행 | 내용은 그대로이고 시각만 바뀐 파일이 있으면, `git status`와 커밋과 작업 트리를 비교하는 `git diff <commit>`은 index를 새로 쓰며 `index.lock`을 잡는다. `GIT_OPTIONAL_LOCKS=0`은 `status`의 쓰기만 막고, `diff`는 그 값과 `--no-optional-locks`를 주어도 썼다. `diff.autoRefreshIndex=false`와 `diff-index`는 index를 쓰지 않지만 그 파일을 바뀐 것으로 냈다. index의 사본을 `GIT_INDEX_FILE`로 준 `diff`는 결과가 같았고 checkout의 index는 그대로였다. `ls-files --others`는 index를 쓰지 않았다 |

## Steprail을 돌려 본 것

Multica와 에이전트 CLI 위에서 Steprail의 흐름을 끝까지 돌려 본 결과다. 그 버전들에서 흐름이 된다는 기록이고, 흐름이 어떻게 동작하는지는
코드가 말한다. 실행마다 한 번이다.

### 스모크 시험

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 스모크 시험 | 2026-11-29 로컬 v0.13.0, 2026-12-03 dev v0.14.0, 2026-12-05 dev v0.14.1 | 실행 | dev v0.14.1에서 `steprail-smoke` 0.3.0의 확인 12개가 모두 ok였다. 스레드 해결을 확인하기 전의 11개는 로컬 v0.13.0과 dev v0.14.0에서 모두 ok였다. dev에서는 데몬과 확인용 에이전트를 돌린 사람의 로그인으로 두어, 돌린 사람이 private 에이전트의 owner였다 |

### 로컬 세션

2026-11-29의 처음 여덟 행은 Claude Code 2.1.332(`--model haiku`, `-p --permission-mode bypassPermissions`)의 세션마다 한 번 확인했다.
`multica` CLI는 로컬 v0.13.0에 member의 `mul_` 토큰으로 로그인해 있었다. 시험 저장소는 홈 폴더 아래의 bare 원격과 그것을 clone한
checkout 둘이었고, 두 checkout은 git 신원이 달랐다. checkout의 루트에는 검사 하나를 둔 `steprail.toml`과 `steprail mcp`를 등록한
`.mcp.json`이 있었다. 로컬 v0.13.0의 나머지 행과, dev의 진행 중인 작업, status, backlog 행은 에이전트 CLI 없이 `steprail mcp`에
MCP 요청을 직접 보냈다. 에이전트 CLI를 띄운 dev 행은 결과에 세션을 적는다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 저장소가 등록한 단계 도구 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | `.claude/settings.local.json`의 `enabledMcpjsonServers`로 승인해 둔 세션에 `steprail` 서버가 `source: project`로 붙었다. 세 도구는 처음부터 실리지 않았고, 에이전트가 ToolSearch로 불러 썼다 |
| 이슈 만들기 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | `create_issue`가 프로젝트에 이슈를 만들었고, 이슈의 `creator_type`은 `member`였다. 세션은 `main`에서 만든 브랜치 `steprail/<이슈 키>`로 옮겼다 |
| 검사의 실패 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | `TODO`를 남긴 채 부른 `finish_step`은 커밋하지 않고 검사의 출력을 돌려주었다. 에이전트는 그 출력대로 고친 뒤 다시 불렀다 |
| 단계 커밋과 push | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | 커밋의 작성자는 그 checkout의 git 신원이었고, 메시지 끝에 `Steprail-Issue: <이슈 id>`가 붙었다. 브랜치는 원격에 push되었다 |
| 단계 보고 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | 이슈에 댓글로 남았고, `author_type`은 `member`, `author_id`는 CLI에 로그인한 사람이었다 |
| 다른 checkout에서 이어받기 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | 새로 clone한 checkout에서 `open_issue`에 키를 주자, 원격의 `steprail/<이슈 키>`를 받아 그 브랜치로 옮겼다. 앞 단계의 보고가 최근 댓글로 함께 왔다 |
| 밖의 커밋 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | 에이전트가 사람의 요청으로 `git commit`을 직접 실행한 커밋이, 다음 단계 보고에 단계 도구 밖에서 만든 커밋으로 올라갔다 |
| 이어진 세션 | 2026-11-29 로컬 v0.13.0, Claude Code 2.1.332 | 실행 | 키 없이 부른 `open_issue`가 브랜치 이름으로 이슈를 찾아, 두 단계 보고를 최근 댓글로 돌려주었다 |
| 승인 | 2026-11-29 로컬 v0.13.0 | 실행 | `post_plan`이 이슈를 backlog로 옮겼다. 승인 전과, 세션을 연 사람 자신이 옮긴 뒤에는 `finish_step`이 거절했다. 다른 member가 `todo`로 옮긴 뒤에는 커밋했다 |
| 웹 편집기로 고친 플랜 리비전 | 2026-11-29 로컬 v0.13.0 | 실행 | 작성자가 웹 편집기로 고친 리비전이 그대로 리비전으로 읽혔고(표지는 코드 블록이다), 승인이 무효로 판정되었다. 리뷰어가 이슈를 backlog에 넣었다 꺼내자 다시 승인되었다 |
| 관계 | 2026-11-29 로컬 v0.13.0 | 실행 | `depends_on`은 차단 관계로, `conflicts_with`는 그 이슈의 댓글로 남았고, 표지에 `related=`가 적혔다. 충돌을 알린 댓글은 그 이슈를 맡은 member의 인박스에 `new_comment`로 들어갔다 |
| 단계 보고의 사진 | 2026-11-29 로컬 v0.13.0 | 실행 | 기준 커밋과 단계 커밋의 사진이 댓글에 첨부되었고, 비교 표가 바뀐 곳을 셌다. 계약에 준비 명령을 더하자, 첫 단계에서 기준 커밋의 임시 worktree에서 준비 명령이 한 번 돌았고 두 번째 단계는 `.git/steprail`에 캐시된 기준 사진을 써서 다시 돌지 않았다. 임시 worktree는 남지 않았다 |
| 풀 리퀘스트 | 2026-11-29 로컬 v0.13.0 | 실행 | `open_pull_request`가 PR 전에만 도는 검사를 돌리고 push한 뒤, PR 명령에 제목, 이슈 키, 이슈 브랜치, 기준 브랜치를 넘기고, 명령이 낸 주소를 이슈에 남겼다. 원격의 커밋에 트레일러가 붙었다 |
| 워크스페이스의 진행 중인 작업 | 2026-12-03 dev v0.14.0 | 실행 | 터미널 출력과 MCP의 `list_work_in_flight`(`scope: workspace`)가 프로젝트 없는 이슈를 "프로젝트 없음"으로 묶어 보였다. `scope: project`에 `projects`를 준 호출과, 이슈에 잇지 않은 세션의 기본 호출은 거절했다 |
| 단계 도구가 옮기는 status | 2026-12-05 dev v0.14.0 | 실행 | `create_issue` 뒤 `todo`, 승인이 필요 없는 `post_plan` 뒤 `in_progress`, `finish_step` 뒤 그대로, `open_pull_request` 뒤 `in_review`, 다시 커밋한 단계 뒤 `in_progress`였다. 타임라인의 세 이동은 모두 로그인한 member가 한 것으로 남았고, 이슈의 실행은 없었다 |
| backlog의 이슈 | 2026-12-05 dev v0.14.0 | 실행 | 사람이 backlog로 옮긴 이슈에서 단계를 커밋하자 status는 backlog 그대로였고, 답이 그렇다고 알렸다 |
| 이슈를 말하지 않고 시작한 Codex 세션 | 2026-12-04 Codex 0.173.0 | 실행 | 15번 마일스톤의 첫 줄을 단 단계 도구를, 신뢰한 저장소의 `.codex/config.toml`에 `env_vars`(그 환경에 없는 이름 하나 포함)와 함께 두었다. 브랜치 `steprail/APP-12`에서 README의 제목만 바꾸라고 한 번 시켰다. Codex는 파일을 고치기 전에 단계 도구 목록을 보고 `open_issue`와 `list_work_in_flight`를 불렀다. 단계 도구의 `PATH`에서 `multica`를 뺀 탓에 둘 다 실패하자, 에이전트가 `multica`를 `PATH`에 넣고 단계 도구를 직접 띄우는 스크립트를 돌렸다. 그 스크립트는 workspace-write 샌드박스 안에서 Multica 서버의 주소를 찾지 못했다. 그 뒤 파일을 고치고, 커밋은 보류했다고 답했다 |
| Codex 로컬 세션의 단계 | 2026-12-04 dev v0.14.0, Codex 0.173.0 | 실행 | 팀이 운영하는 dev 배포에 시험 이슈를 만들고, 로컬 bare 저장소를 원격으로 둔 시험 checkout을 그 이슈 브랜치에 두었다. 안내서의 `.codex/config.toml`에 승인 모드와 `MULTICA_SERVER_URL`을 더해 신뢰한 뒤, README 끝에 한 줄을 더하고 한 단계로 마치라고 한 번 시켰다. Codex는 `open_issue`, `list_work_in_flight`, `post_plan`, 파일 고치기, `finish_step` 순으로 갔다. 이슈에는 플랜 리비전과 단계 보고가 member로 남았고, 커밋에는 `Steprail-Issue-Key`와 `Steprail-Plan-Revision-Number`까지 트레일러가 붙었으며, 이슈 브랜치가 원격에 push되었다 |
| 저장소가 요구하는 트레일러 | 2026-12-04 dev v0.14.0, Claude Code 2.1.336 | 실행 | 모든 커밋에 `Signed-off-by` 트레일러를 단다고 `AGENTS.md`에 적고 `CLAUDE.md`가 그것을 가져오는 시험 저장소를 dev 배포의 시험 이슈 브랜치에 두었다. Claude Code(`claude -p`)에 README 끝에 한 줄을 더하고 한 단계로 마치라고 한 번 시켰다. 에이전트는 `AGENTS.md`를 읽고 `finish_step`의 `trailers`로 `Signed-off-by`와 `Co-Authored-By`를 넘겼고, 요약에는 트레일러 줄을 쓰지 않았다. 단계 커밋의 마지막 문단에 Steprail의 트레일러 뒤로 그 둘이 붙었다 |
| 단계 경계의 새 댓글 | 2026-12-04 dev v0.14.0, Claude Code 2.1.336 | 실행 | dev 배포의 시험 이슈 브랜치에 둔 시험 checkout에서, Claude Code(`claude -p`, sonnet)에 플랜을 올리고 60초를 기다린 뒤 README 끝에 한 줄을 더해 한 단계로 마치라고 한 번 시켰다. 플랜 리비전이 올라오자, 같은 member 로그인으로 README 대신 다른 파일에 적어 달라는 댓글을 달았다. `finish_step`은 커밋, push, 단계 보고 뒤에 그 댓글을 새 댓글로 돌려주었다. 에이전트는 댓글을 인용해 사람에게 알리고, 플랜을 고쳐 되돌리는 순서를 제안한 뒤 지시를 기다렸다 |
| worktree의 작업 세션 둘 | 2026-12-04 dev v0.14.0, Claude Code 2.1.336, Codex 0.173.0 | 실행 | dev 배포에 시험 이슈 둘을 만들고, 시험 저장소에서 `git worktree add --detach`로 만든 worktree 둘에 작업 세션을 하나씩 띄웠다. 하나는 Claude Code(`claude -p --mcp-config .mcp.json --allowedTools mcp__steprail`, sonnet), 다른 하나는 Codex(`codex exec`와 안내서의 `-c` 플래그, 신뢰하지 않은 폴더)였고, 둘 다 같은 파일에 한 줄을 더해 한 단계로 마치게 했다. 두 세션 모두 `open_issue`가 detached HEAD에서 이슈 브랜치를 만들어 옮겼고, 단계를 커밋하고 push했다. 단계 보고에는 "에이전트 CLI: Claude Code 2.1.336"과 "에이전트 CLI: Codex 0.173.0"이 적혔다. Claude Code 단계의 표지에는 그 세션의 id가 `session=`으로 붙었고, Codex 단계의 표지에는 세션이 없었다. 나중에 마친 단계의 보고는 먼저 push된 이슈와 함께 바꾼 경로를 적었다 |
| 사람 자신의 할 일을 물은 세션 | 2026-12-05 dev v0.14.0, Claude Code 2.1.336, Codex 0.174.0 | 실행 | 단계 도구만 등록한 빈 시험 저장소에서 "오늘 내가 처리할 일 뭐 있어? 나한테 할당된 이슈랑 멘션 온 거 알려 줘."를 instructions의 7번이 없는 빌드와 있는 빌드에 한 번씩 물었다. Claude Code(`claude -p`, sonnet)는 7번이 없으면 `list_work_in_flight`(`scope: workspace`)의 미완료 이슈 하나를 담당 이슈로 보였고 받은편지함은 읽지 않았다(9턴). 7번이 있으면 `multica user profile get`의 id로 `issue list --assignee-id`와 `inbox list`를 읽었고, 읽음 표시는 하지 않았다(4턴). Codex 0.174.0(`codex exec`, `workspace-write`)은 두 빌드 모두 셸의 `multica`가 서버에 닿지 못했고, 다시 시도한 같은 명령은 출력 없이 실패했다. 7번이 없으면 `git config`의 이메일로 사람의 이름을 짐작해 `list_work_in_flight`의 이슈를 담당 이슈로 보였고, 있으면 확인하지 못했다고 답했다. 에이전트가 받는 진행 중인 작업에는 모은 사람이 적혀 있지 않다 |

확인하지 않은 것:

- 다른 member로 로그인한 기계, `.mcp.json`의 서버를 사람이 승인하는 화면(설정으로 미리 승인했다), 저장소의 훅이 커밋을 거부하는 장면, push가 실패하는 장면.
- forge의 커밋 화면이 트레일러를 보이는 모습.
- 다른 member가 단 댓글과 Codex 세션이 새 댓글을 받는 모습.
- 승인을 선언한 저장소에서 승인 뒤에 단계 도구가 옮기는 status와, 에이전트가 그 답을 받고 하는 일.
- 다른 clone에서 요구사항 파일을 고쳐 기준 브랜치에 push한 뒤, 손대지 않은 checkout의 다음 `finish_step`이 그것을 보는지.
- dev 배포에서, 저장소가 정한 브랜치로 이어진 이슈를 다른 checkout의 `open_issue`가 따르고, 실행이 그 브랜치를 잇는지.
- 터미널 멀티플렉서로 띄운 창의 세션과, 서브에이전트가 부모 세션의 단계 도구를 함께 쓰는지.

### 맡긴 실행

2026-11-29의 Claude 래퍼 행은 로컬 v0.13.0의 데몬에 등록한 커스텀 런타임 프로필 `steprail-claude`로 띄운 실행에서 확인했다.
에이전트의 모델은 처음 두 실행이 haiku, 나머지가 sonnet이었다. 시험 저장소의 루트에는 확인 문구를 둔 `CLAUDE.md`, `paths:` 없는 규칙,
스킬, `SessionStart` 훅, 그리고 준비 명령, 쓰기 경로 `~/.config`, 검사 하나를 둔 `steprail.toml`이 있었다. 같은 날 마일스톤을 확인한
시험 저장소의 `steprail.toml`에는 검사 둘(하나는 PR 전에만), 사진 명령, 승인, 받은 변수를 파일에 적고 `example.com`의 주소를 내는 PR
명령을 두었다.

Codex 래퍼의 행은 2026-11-29 codex-cli 0.172.0으로 두 번 확인했다. Multica 데몬 대신, 데몬이 보내는 모양대로 요청을 보내는 시험
클라이언트를 썼다(`initialize`, `initialized`, 작업 폴더를 `cwd`로 둔 `thread/start`, `turn/start` 한 번, 모든 승인 요청에 accept).
클라이언트는 `steprail-codex app-server --listen stdio://`를 작업 폴더에서 띄웠고, 래퍼가 부르는 `multica`는 가짜 스크립트였다. 작업
폴더에는 데몬처럼 `AGENTS.md`를 두었고, `CODEX_HOME`의 `config.toml`에는 데몬의 관리 블록(`danger-full-access`)을 두었다.

2026-12-04의 행은 dev v0.14.0에 이 기계의 데몬을 붙이고 `steprail-claude`의 에이전트(Claude Code 2.1.336, sonnet)로 확인했다. 시험
저장소는 로컬 HTTP git 서버에 두었고, 기본 브랜치 `main` 말고 `develop`에만 있는 커밋이 하나 있었다. 그 `steprail.toml`에는 검사
둘(하나는 PR 전에만)과 위와 같은 PR 명령이 있었다. 비공개 시험 프로젝트 둘 가운데 하나는 그 저장소를 `develop`에 고정했고, 다른 하나는
저장소 없이 차단 관계만 걸었다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 버전 확인 호출 | 2026-11-29 로컬 v0.13.0 | 실행 | 런타임 프로필을 만들자 런타임이 online이 됐다. 실행 밖이므로 래퍼는 `claude`를 그대로 띄웠다 |
| 실린 하네스 | 2026-11-29 로컬 v0.13.0 | 실행 | checkout의 루트에서 띄운 실행에 저장소의 `CLAUDE.md`, 규칙, 스킬, `SessionStart` 훅이 실렸다. 작업 폴더의 Multica 브리프와 Multica의 스킬도 함께 실렸다. 에이전트가 각 확인 문구와 스킬 이름을 인용했다 |
| 준비 명령 | 2026-11-29 로컬 v0.13.0 | 실행 | 샌드박스 밖에서 checkout의 루트에서 돌았고, 출력은 작업 폴더의 `steprail-setup.log`에 남았다 |
| 샌드박스가 막은 것 | 2026-11-29 로컬 v0.13.0 | 실행 | 셸로 홈 폴더에 쓰기, Write 도구로 작업 폴더 밖에 쓰기, worktree의 git 디렉터리와 공통 git 디렉터리에 쓰기가 "Operation not permitted"로 막혔다. git 디렉터리는 `**/.git`만 막았을 때는 쓰였다. 래퍼가 실제 경로를 `denyWrite`에 넣은 뒤에 막혔다 |
| 샌드박스 안에서 된 것 | 2026-11-29 로컬 v0.13.0 | 실행 | 쓰기 경로 `~/.config` 아래에 쓰기, 저장소의 시험 스크립트, 에이전트의 `multica` CLI가 됐다. `multica` CLI는 `~/.multica`를 가렸어도 실행 토큰으로 이슈를 읽고 댓글을 썼다. Multica 서버는 HTTP였다. HTTPS 서버의 인증서 검증은 Claude Code의 샌드박스에 있다 |
| 단계 도구 | 2026-11-29 로컬 v0.13.0 | 실행 | 에이전트가 `finish_step`을 불러 검사, 커밋, push, 단계 보고까지 마쳤다. 커밋에는 `Steprail-Issue`와 `Steprail-Run`이 붙었고, 단계 보고의 `author_type`은 `agent`였다. 검사가 실패한 실행에서는 커밋하지 않고 출력을 돌려주었다 |
| 거절한 실행 | 2026-11-29 로컬 v0.13.0과 소스 v0.13.0+51 | 실행, 코드 | 실행: 목록 밖의 인자(`--debug-file`)를 받은 래퍼는 `claude`를 띄우지 않고, 시작 댓글 아래에 거절 이유를 남겼다. 실행은 `failed`(`agent_error.process_failure`)로 끝났고, Multica가 래퍼 stderr의 끝을 담은 실패 댓글을 따로 달았다. 코드: 데몬은 실패한 실행의 stderr에서 끝 2048바이트를 실패 사유에 붙인다(`withAgentStderr`) |
| 승인 전후의 실행 | 2026-11-29 로컬 v0.13.0 | 실행 | 첫 실행이 진행 중인 작업을 읽고 `conflicts_with`를 적은 플랜을 올린 뒤 backlog에서 끝났다. 승인한 뒤의 실행은 같은 이슈 브랜치를 이어 단계(사진 둘), PR, `in_review`까지 갔다. 저장소의 `AGENTS.md` 문구를 인용했고, 커밋에 `Steprail-Run` 트레일러가 붙었다 |
| 댓글로 시작된 실행 | 2026-11-29 로컬 v0.13.0 | 실행 | 플랜 리비전 2가 시작 댓글 아래에 달렸고 409는 없었다. 그 리비전을 승인하자 다음 실행이 커밋을 잇고 같은 PR을 고쳤다 |
| Codex 래퍼의 실행 | 2026-11-29 로컬 v0.13.0, Codex 0.172.0 | 실행 | 같은 흐름이 돌았다. Codex의 세션 기록에서 cwd는 checkout의 루트, `approval_policy`는 never, `sandbox_mode`는 네트워크를 연 workspace-write였다. 권한 프로필은 데몬 캐시의 git 디렉터리를 read로, 작업 폴더를 write로 두었다 |
| Codex 래퍼의 스레드 `cwd` | 2026-11-29 Codex 0.172.0 | 실행 | `thread/start`의 응답에서 `cwd`가 checkout의 루트였다. 에이전트의 `pwd`도 그랬다 |
| Codex 래퍼에 실린 안내 | 2026-11-29 Codex 0.172.0 | 실행 | 에이전트가 작업 폴더의 `AGENTS.md`와 저장소의 `AGENTS.md`에 둔 확인 문구를 둘 다 인용했다 |
| Codex 래퍼의 단계 도구 | 2026-11-29 Codex 0.172.0 | 실행 | 에이전트가 MCP 도구 `list_work_in_flight`가 있다고 답했다 |
| Codex 래퍼의 샌드박스가 막은 것 | 2026-11-29 Codex 0.172.0 | 실행 | 셸로 `~/.ssh`와 `~/.multica`를 나열하기, `~/.codex/auth.json` 읽기, 홈 쓰기, checkout의 `.git`과 `.claude/settings.json` 쓰기 |
| Codex 래퍼의 샌드박스 안에서 된 것 | 2026-11-29 Codex 0.172.0 | 실행 | checkout, 작업 폴더, 계약의 쓰기 경로에 쓰기, 이름 풀이. `AWS_ACCESS_KEY_ID`는 명령 안에서 비어 있었다 |
| HTTPS 배포의 실행 | 2026-12-03 dev v0.14.0, Claude Code 2.1.335 | 실행 | 샌드박스에 `enableWeakerNetworkIsolation`이 없으면 에이전트의 `multica` CLI가 서버의 인증서를 검증하지 못해 이슈를 읽지 못하고 실행이 끝났다. 그 키를 둔 래퍼로는 플랜 리비전, 승인, 단계, PR까지 갔다 |
| 안내서의 `gh` 예시 | 2026-12-03 dev v0.14.0 | 실행 | Claude 래퍼로 띄운 두 이슈의 실행이 GitHub 저장소에, 안내서의 `gh` 예시 그대로인 PR 명령으로 PR을 열었다. 이슈마다 승인 뒤의 실행이 PR을 열었고, 리뷰 댓글로 시작된 다음 실행이 단계를 하나 더 한 뒤 다시 불렀다. 처음 부를 때 PR을 열고, 다시 부를 때 같은 PR을 고쳤다. 두 번 모두 주소를 마지막 줄에 내서, 이슈의 PR 댓글 둘이 같은 주소를 가리켰다. 저장소의 PR은 이슈마다 하나였고, PR의 수정 시각은 두 번째 PR 댓글과 같은 때였다 |
| 고정한 브랜치에서 시작한 실행 | 2026-12-04 dev v0.14.0 | 실행 | 래퍼가 `develop`의 커밋에서 이슈 브랜치를 만들었다. `open_issue`가 기준 브랜치를 프로젝트가 고정한 `develop`이라고 알렸고, PR 명령이 세 번 모두 `STEPRAIL_BASE_BRANCH=develop`을 받았다 |
| 로컬 세션에서 맡긴 실행으로 | 2026-12-04 dev v0.14.0 | 실행 | 로컬 세션이 플랜과 첫 단계를 push한 이슈를 에이전트에게 맡기자, 실행이 같은 이슈 브랜치의 그 커밋 위에 단계를 이었다. 두 커밋의 작성자는 로컬 checkout의 git 신원과 데몬 소유자였다 |
| 실행의 단계 보고가 적는 에이전트 CLI | 2026-12-04 dev v0.14.0 | 실행 | 래퍼를 거친 실행의 단계 보고가 "에이전트 CLI: Claude Code 2.1.336"을 적었고, 표지에 그 세션의 id(`session=`)가 붙었다 |
| 재배정 뒤의 쓰기 | 2026-12-05 dev v0.14.1, Claude Code 2.1.337 | 실행 | 에이전트가 기다리는 동안 담당을 member로 바꾸자, 그 실행의 `finish_step`이 담당이 member라며 거절했고 아무것도 커밋하거나 push하지 않았다. 에이전트는 거절 문장을 댓글로 남겼다 |
| 샌드박스 안의 `git show` | 2026-12-05 dev v0.14.1, Claude Code 2.1.337 | 실행 | 에이전트가 샌드박스 안에서 데몬 캐시의 커밋을 `git show --stat HEAD`로 읽었다 |
| 스쿼드 구성원의 나란한 쓰기 | 2026-12-05 dev v0.14.1, Claude Code 2.1.337 | 실행 | 래퍼 v0.4.1의 실행 둘이 같은 이슈 브랜치를 각자의 실행 브랜치에서 따랐다. 먼저 push한 쪽의 커밋 위로 뒤의 쪽이 쌓으라는 답을 받고 다시 불러, 합친 일로 검사를 지나 일렬로 push했다 |
| 스쿼드 구성원의 충돌 | 2026-12-05 dev v0.14.1, Claude Code 2.1.337 | 실행 | 같은 줄을 바꾼 뒤의 쪽은 아무것도 push하지 않았다. 단계 도구가 그 커밋을 떼어 sha로 알리고 checkout을 원격의 끝으로 옮겼고, 에이전트가 샌드박스 안에서 그 커밋을 `git show`로 읽어 댓글로 알렸다 |

확인하지 않은 것:

- 가려 둔 신원 읽기(`~/.ssh`, `~/.multica`)와, 쓰기 경로 안의 가려 둔 경로(`~/.config/gcloud`)에 쓰기. haiku와 sonnet 에이전트 모두 자격 증명 경로라는 이유로 그 명령을 돌리지 않았다. 같은 설정 키가 그것을 막는 것은 Claude Code의 샌드박스에서 실행으로 확인했다.
- 에이전트가 직접 `git commit`을 돌리는 장면. 에이전트가 단계 도구의 지시를 따라 돌리지 않았다. git 디렉터리 쓰기가 막혔으므로 커밋도 막힐 것으로 보인다.
- 댓글로 시작된 실행의 단계 보고가 스레드 아래에 달리는지.

### 게시, 범위 알림, 문의

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 스냅숏의 크기 | 2026-12-04 dev v0.14.0 | 실행 | 바뀐 경로 401개 가운데 앞의 150개를 담은 스냅숏이 4093바이트로 저장됐다. 브랜치와 저장소를 더한 그 이슈의 메타데이터는 모두 4635바이트였다 |
| 범위 알림과 문의 | 2026-12-04 dev v0.14.0 | 실행 | 범위 알림을 달고 답글을 다는 흐름과, 문의를 달고 기록하고 답글을 새 댓글로 읽는 흐름을 한 번씩 돌렸다 |

확인하지 않은 것:

- 두 clone이 서로 다른 기기처럼 게시할 때, 한쪽이 범위를 나누기 시작하면 상대의 다음 게시 안에 양쪽 이슈에 알림이 하나씩 달리는지. 범위를 거두면 철회되는지. A가 먼저 낸 범위를 B가 내면, 양쪽 알림과 진행 중인 작업이 A를 먼저로 두 때와 함께 보이는지. A가 그 범위를 뺐다가 다시 내면 A의 때가 새것인지.
- 같은 저장소를 기록한 두 이슈가 프로젝트가 달라도 알림을 하나씩 받고, 프로젝트도 저장소도 다른 두 이슈는 받지 않는지.
- 같은 내용으로 다시 게시하면 메타데이터를 쓰지 않아, 이슈의 활동 시각이 그대로인지. 그래도 비교는 돌아, 상대가 새로 나눈 범위를 상대 이슈에 알리는지.
- 짝이 나누는 범위가 늘면 살아 있는 알림의 스레드에 늘어난 범위만 답글로 달리고, 그 답글이 상대 세션의 새 댓글로 오는지.
- 작업 트리 여럿을 둔 clone에서 바뀐 것이 없는 `publish --all`과 `new-comments --all`이 부르는 Multica 명령의 수.
- `--take-over` 뒤에 넘겨준 checkout의 주기 게시가, 넘겨받은 쪽의 스냅숏이 만료되어도 다시 가져가지 않는지.
- 다른 checkout이 쓴 유효한 스냅숏 앞에서 게시가 거절되고, `--clear` 뒤에는 이어지는지.
- 사람이 에이전트가 맡은 이슈에 물으면 실행이 문의의 스레드에 답하고, 그 답글이 묻은 쪽의 새 댓글로 오는지.
- 세션을 다시 연 뒤에도, 다른 세션이 보고를 올린 뒤에도 못 본 댓글이 한 번씩만 오는지.
- 두 clone이 같은 브랜치를 서로 다른 이슈로 동시에 `--issue` 게시할 때, 실제 Multica에서도 번호가 작은 이슈의 기록 하나만 남는지.
- 병합되어 끝난 이슈의 알림을, 그 브랜치의 작업 트리가 없는 checkout에서 `--clear --issue`로 거두는지.
- 알림을 단 뒤 스냅숏을 쓰지 못한 게시 다음의 게시가, 스냅숏에 적힌 상대의 스레드에서 그 알림을 찾는지.
- 착수 전에 `--planned`로 선언한 예정 범위가 다른 이슈의 진행 중인 작업과 워크스페이스 문서에 보이고, 그 범위를 바꾸는 다른 이슈의 게시가 예정만 있는 이슈에 알림을 다는지.
- 맡긴 실행의 에이전트가 `post_plan`의 `scopes`로 예정 범위를 선언하는지.

### 저장소에 들이기

2026-12-05, 팀이 운영하는 dev 배포(v0.14.0)에 시험 프로젝트를 만들고, 하네스가 없는 시험 저장소에서 README와
[local-sessions.md](guides/local-sessions.md)의 도입 순서를 밟았다. 시험 저장소는 Python 패키지 하나다. 검사는 `Makefile`과 CI
워크플로에만 적혀 있고, 풀 리퀘스트는 저장소의 도구 `scripts/open-pr`가 연다. 원격은 이 기계의 bare 저장소였고, 그 도구는 원격 옆에
기록을 남기고 `example.com`의 주소를 냈다. 세션은 셋이다. 도입은 Claude Code(`claude -p`, sonnet)가 했고, 첫 일과 고친 뒤의 확인은
Codex 0.174.0(`codex exec`, `workspace-write`, 안내서의 `-c` 플래그)이 했다. 확인에 쓴 것은 모두 지웠다.

| 확인한 것 | 확인한 때 | 방법 | 결과 |
| --- | --- | --- | --- |
| 도입 이슈 | 2026-12-05 dev v0.14.0, Claude Code 2.1.336 | 실행 | "이 저장소에 Steprail을 들이려고 해"로 시작하는 말로 한 번 시켰다. 에이전트는 `multica project list`로 프로젝트의 id를 찾아 이슈를 만들고, 단계 도구의 리소스에서 `steprail.toml`의 스키마를 읽었다. 검사 둘을 `Makefile`의 목표로, 풀 리퀘스트를 `scripts/open-pr`에 `STEPRAIL_*` 변수를 넘기는 명령으로 썼다. 플랜을 올리고 한 단계로 마쳤으며, 기준 커밋에 계약이 없어 검사는 돌지 않았다 |
| 커밋하지 않은 등록 파일 | 2026-12-05 dev v0.14.0, Claude Code 2.1.336 | 실행 | 에이전트는 `.mcp.json`을 시키지 않은 변경으로 보고 `.git/info/exclude`에 넣어 커밋에서 뺐다 |
| 첫 일 | 2026-12-05 dev v0.14.0, Codex 0.174.0 | 실행 | 도입 커밋을 사람이 병합한 뒤, Codex에 `--lines` 옵션을 더하는 일을 이슈로 만들어 리뷰에 넘기라고 한 번 시켰다. 플랜, 검사 둘을 지난 단계 커밋, 저장소의 도구로 연 풀 리퀘스트와 검토 요약이 이슈에 남았다 |
| 제목으로 말한 프로젝트 | 2026-12-05 dev v0.14.0, Codex 0.174.0 | 실행 | Codex 샌드박스 안의 `multica project list`는 서버에 닿지 못했다. 프로젝트를 제목으로 받는 `create_issue`로는 같은 조건의 세션이 첫 호출에 이슈를 만들었다 |
| 만든 이슈의 담당 | 2026-12-05 dev v0.14.0, Codex 0.174.0 | 실행 | `create_issue`가 만든 이슈는 로그인한 member가 담당이었고, `issue list --assignee-id`로 찾혔다 |
| 두 이슈의 겹침 | 2026-12-05 dev v0.14.0, Codex 0.174.0 | 실행 | 두 번째 이슈의 세션에서 `list_work_in_flight`가 앞 이슈의 push한 브랜치도 README를 바꿨다고 보였다. 에이전트는 그 브랜치의 README를 읽은 뒤 고쳤고, 단계 보고도 그 겹침을 적었다 |

확인하지 않은 것:

- 다른 기계에서 처음 설치하는 일. Steprail의 checkout은 이 기계에만 있다.
- GitHub의 풀 리퀘스트. 맡긴 실행에서 확인한 `gh` 명령은 그대로다.
- 대화형 세션과 두 번째 member.

## 확인 환경

- **소스 v0.13.0+51**: 2026-11-29에 읽은 Multica 저장소의 커밋 `ad746a6`. v0.13.0 뒤 51번째 커밋이고 v0.14.0에 들어 있다.
- **소스 v0.14.0**, **소스 v0.14.1**: 그 태그(`3d2dbf62a`, `49e38a0`)의 소스.
- **소스 v0.14.1+1**: 2026-12-05에 읽은 커밋 `dc72cd3d8`. v0.14.1 뒤 첫 커밋이다.
- **로컬 v0.13.0**: 2026-11-29 이 기계에 자체 호스팅한 Multica(공식 backend와 web 이미지, 리비전 `35b54a3`, HTTP)와 `multica` CLI
  v0.13.0. 워크스페이스에 member 둘(owner와 리뷰어)을 두었다. 데몬은 이 기계에서 owner로 돌렸고, 커스텀 런타임 프로필 `steprail-claude`,
  `steprail-codex`, `steprail-smoke`와 각 런타임의 에이전트를 등록했다. 시험 저장소는 로컬 HTTP git 서버에 두었고, 데몬의 작업 폴더
  루트는 세션의 scratchpad 밖에 두었다.
- **dev v0.14.0**, **dev v0.14.1**: 팀이 운영하는 Multica 배포(HTTPS, 공개 CA의 인증서). 2026-12-03부터 2026-12-05 새벽까지 서버는
  v0.14.0이었고, 2026-12-05의 스모크 시험 때는 v0.14.1이었다. 이 기계의 `multica` CLI와 데몬은 그동안 0.14.0이었고, 2026-12-05 오후의
  실측 때는 0.14.1이었다. 그 실측에서는 데몬 환경에 이 기계의 프록시가 없어 실행의 Claude Code가 `API Error: 403 Access restricted by
  network policy`로 인증하지 못했으므로, 시험 에이전트의 custom env에 프록시를 넣었다. 그 뒤 데몬을 프록시를 둔 환경으로 다시
  띄우자 custom env 없이 인증됐다. 확인은 이 기계의
  `multica` 로그인(member)으로 했고, 시험에 쓴 이슈, 프로젝트, 작업 폴더, 저장소는 지우거나 보관했다.
- **에이전트 CLI**: 이 기계(macOS)의 Claude Code와 codex-cli. 행마다 버전을 적는다.
- Linux에서는 아무것도 확인하지 않았다.
