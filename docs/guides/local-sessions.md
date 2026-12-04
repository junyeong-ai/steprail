# 로컬 세션에서 단계 도구 쓰기

자기 checkout의 루트에서 연 Claude Code나 Codex 세션을 Multica 이슈에 잇는 방법이다. 이어진 세션은 단계마다 검사를 지난 커밋을 push하고, 이슈에
단계 보고를 남긴다. 팀은 그 이슈에서 일을 지켜본다.

## 준비

- 이 저장소의 checkout과, 그 `rust-toolchain.toml`이 정한 Rust 툴체인.
- git과, Claude Code나 Codex.
- `multica` CLI와 그 로그인(`multica login`). 단계 도구는 이 로그인으로 이슈를 만들고 단계 보고를 쓰므로, 보고는 로그인한 사람의 이름으로
  남는다.

## 설치

이 저장소의 checkout에서 설치한다. `steprail`이 `~/.cargo/bin`에 놓인다. 이 저장소를 갱신한 뒤에는 같은 명령으로 다시 설치한다.

```bash
cargo install --path crates/steprail-cli --locked
```

## 저장소에 등록하기

### Claude Code

일할 저장소의 루트에 `.mcp.json`을 두고 커밋한다. 그 저장소에서 세션을 열면 Claude Code가 이 서버를 쓸지 한 번 묻는다.
`timeout`은 도구 호출 하나를 기다리는 시간(밀리초)이다. 한 번의 호출이 검사를 차례로 모두 돌고, 검사마다 저장소 계약의 한도가 있으니
Claude Code의 기본값에 맡기지 않고 하루로 둔다. 래퍼도 실행에서 같은 값을 둔다.

```json
{
  "mcpServers": {
    "steprail": { "command": "steprail", "args": ["mcp"], "timeout": 86400000 }
  }
}
```

저장소가 등록하지 않았으면 자기 기계에서만 등록한다.

```bash
claude mcp add-json steprail '{"command":"steprail","args":["mcp"],"timeout":86400000}'
```

### Codex

일할 저장소의 루트에 `.codex/config.toml`을 두고 커밋한다. `tool_timeout_sec`은 Claude Code의 `timeout`과 같은 하루를 초로 적은 것이다.

```toml
[mcp_servers.steprail]
command = "steprail"
args = ["mcp"]
tool_timeout_sec = 86400
env_vars = ["SSH_AUTH_SOCK", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "https_proxy", "http_proxy", "no_proxy"]
```

- Codex는 신뢰한 저장소에서만 이 파일을 읽는다. 신뢰하지 않은 저장소에서는 프로젝트 설정이 꺼져 있다고 경고하고 단계 도구 없이 연다.
  그 저장소의 루트에서 `codex exec --trust "이 저장소를 신뢰한다"`를 한 번 돌리면, `~/.codex/config.toml`에 그 경로가 신뢰한 프로젝트로
  남는다. 신뢰는 그 경로 하나에만 미치므로 checkout마다 한 번 한다.
- Codex는 단계 도구에 `PATH`, `HOME` 같은 일부 환경 변수만 넘기고, 그 밖의 변수는 `env_vars`에 적은 이름만 넘긴다. 단계 도구가 돌리는
  git, `gh`, `multica`와 검사는 그 환경에서 돈다. 위의 목록은 ssh 에이전트와 프록시의 이름이고, 검사가 읽는 도구의 변수(`JAVA_HOME`
  같은 것)는 저장소가 더한다. 셸에서 지난 시험이 `finish_step`의 검사에서 실패하면 먼저 이 목록을 본다.
- Codex는 단계 도구를 부를 때마다 승인을 요구한다. `default_tools_approval_mode = "approve"`를 더하면 묻지 않는다. 그러면 그 저장소의
  모든 Codex 사용자에게, 단계 도구가 묻지 않고 push하고 그 사람의 이름으로 이슈에 쓴다.
- 사용자 설정(`codex mcp add`)에는 등록하지 않는다. 그 사람의 모든 Codex 세션에 단계 도구가 붙는다.
- Multica 실행은 이 파일을 읽지 않고, 래퍼가 단계 도구를 따로 넘긴다. 데몬이 도는 기계에서 실행의 checkout을 신뢰하지 않는다. 신뢰하면
  이 파일의 단계 도구 설정이 래퍼의 것과 섞인다.

### 기준 브랜치

단계 도구는 기준 커밋을 HEAD와 기준 브랜치의 merge-base로 정한다. 기준 브랜치는 이슈의 Multica 프로젝트가 저장소 자원에 고정한
브랜치이고, 고정한 것이 없거나 브랜치가 아니면 원격의 기본 브랜치다. 기본 브랜치는 `origin/HEAD`가 가리키는 브랜치이고, `origin/HEAD`가
없거나 지금은 없는 브랜치를 가리키면 단계 도구가 원격에 묻는다. 기준 브랜치를 이 checkout이 아직 가져오지 않았으면 단계 도구가 가져온다.

- 프로젝트가 저장소 자원을 여럿 두고 그중에 ref를 고정한 것이 있으면, 어느 것이 이 checkout인지 알 수 없어 기본 브랜치를 쓴다.
- `open_issue`와 `create_issue`의 답이 기준 브랜치와 그렇게 정한 까닭을 알린다. 이슈 브랜치는 지금 있던 커밋에서 만들어지므로, 기준
  브랜치 위에서 만들려면 먼저 그 브랜치로 옮긴다.

## 저장소에 들이기

Steprail을 처음 들이는 저장소는 그 일 자체를 이슈 하나로 한다. 그러면 계약이 팀의 리뷰를 거쳐 들어가고, 단계 도구가 그 계약을 읽어 본
뒤에 커밋한다.

1. 위처럼 단계 도구를 등록하고 세션을 다시 연다. Codex는 처음 한 번 그 저장소를 신뢰한다.
2. "이 저장소에 Steprail을 들이는 이슈를 만들어 줘"처럼 이슈를 만든다.
3. 저장소의 검사와 풀 리퀘스트 명령, 플랜 승인 여부를 알려 주고 `steprail.toml`을 쓰게 한다. 에이전트는 `steprail.toml`과
   `pictures.json`의 형식을 단계 도구의 리소스(`steprail://contracts/<파일>`)에서 읽는다. 그 내용은 이 저장소의 `contracts/`와 같다.
4. 단계를 마치게 한다. 단계 도구가 계약을 읽지 못하면 커밋하지 않고, 어디가 잘못됐는지 에이전트에게 돌려준다. 기준 커밋에 아직
   계약이 없으므로 이 단계에서 도는 검사는 없다.
5. 기준 커밋에 아직 `[pull_request]` 명령이 없으므로 풀 리퀘스트는 사람이 연다. 병합되면 그 커밋에서 시작한 브랜치부터 계약이
   적용된다.

## 검사 선언하기

단계 도구는 기준 커밋의 `steprail.toml`에서 검사를 읽어 차례로 돌린다. 모든 검사가 0으로 끝나야 커밋한다. 파일이 없으면 검사 없이 커밋한다.
형식은 `contracts/steprail-toml.v0.schema.json`이다.

```toml
version = 0

[[checks]]
name = "lint"
run = "cargo clippy --all-targets -- -D warnings"

[[checks]]
name = "test"
run = "cargo test"
timeout = "20m"
```

`run`은 checkout의 루트에서 `sh -c`로 돈다. `timeout`을 넘긴 검사는 그 프로세스 묶음을 통째로 끝내고 실패로 친다. 적지 않으면 10분이다.

단계마다 돌리기에는 오래 걸리는 검사는 `when = "pull_request"`로 둔다. 그 검사는 풀 리퀘스트를 열거나 고치기 전에만 돈다. 풀 리퀘스트
전에는 모든 검사가 돈다. `[pull_request]` 명령이 없으면 그런 검사는 돌 때가 없으므로, 단계 도구는 그 계약을 받지 않는다.

```toml
[[checks]]
name = "e2e"
run = "npm run test:e2e"
timeout = "30m"
when = "pull_request"
```
기준 커밋에서 읽으므로, 브랜치에서 고친 `steprail.toml`은 그 변경이 기준 브랜치에 들어간 뒤 그 커밋에서 시작한 브랜치부터 적용된다.
그 전에도 단계 도구는 커밋하거나 풀 리퀘스트로 넘길 `steprail.toml`을 읽어 보고, 읽지 못하거나 일반 파일이 아니면 커밋하지 않는다.
단계 도구 밖의 커밋으로 읽히지 않는 계약이 기준 브랜치에 들어가면, 그 커밋에서 시작한 브랜치에서는 단계 도구가 커밋하지 않고 실행도
시작되지 않는다. 그때는 기준 브랜치에서 단계 도구 없이 계약을 고치고, 그 브랜치를 고친 커밋 위로 rebase하거나 고친 커밋을 병합한다.

## 사진 선언하기

화면을 바꾸는 저장소는 사진 명령을 선언할 수 있다. 그러면 단계 보고에 기준 커밋과 단계 커밋의 사진 비교가 붙고, 다른 사진만 나란히 첨부된다.

```toml
[evidence.pictures]
run = "npm run pictures"
timeout = "10m"
```

- 명령은 `$STEPRAIL_EVIDENCE_DIR`가 가리키는 폴더에 PNG, JPEG, WebP 이미지와 `pictures.json`을 쓴다. 형식은
  `contracts/steprail-pictures.v0.schema.json`이다.

  ```json
  {"pictures": [{"place": "settings/members", "state": "empty", "file": "members-empty.png"}]}
  ```

- 곳(`place`)과 상태(`state`)는 글자와 숫자를 `-`, `_`, `.`, `/`로 이은 이름이고, 같은 곳과 상태는 한 번만 적는다. 한 목록은 100장까지,
  한 장은 10MiB까지다. 목록의 파일은 그 폴더 안의 일반 파일이어야 하고, 심볼릭 링크를 거치면 받지 않는다.
- 단계 커밋의 사진은 checkout의 루트에서 찍는다. 기준 커밋의 사진은 임시 worktree에서 준비 명령을 돌린 뒤 찍는다. 찍은 것은 git 공통
  디렉터리의 `steprail/pictures/<커밋>`에 남겨, 같은 기준 커밋에서는 다시 찍지 않는다.
- 비교는 이미지의 해시로 한다. 같은 화면을 찍으면 같은 바이트가 나오도록, 시각, 애니메이션, 무작위 값은 고정한다.
- 사진을 찍지 못해도 단계는 선다. 단계 보고에는 이유만 적고, 명령의 출력은 에이전트에게만 돌려준다.

## 풀 리퀘스트 선언하기

에이전트가 일을 리뷰에 넘길 때 단계 도구가 돌릴 명령을 선언한다. 명령은 그 브랜치의 풀 리퀘스트가 열려 있으면 고치고, 없으면 연다. 그리고
풀 리퀘스트의 http나 https 주소를 표준 출력의 마지막 줄에 낸다. GitHub에서는 이렇게 쓸 수 있다.

```toml
[pull_request]
run = '''
url=$(gh pr view "$STEPRAIL_ISSUE_BRANCH" --json url,state --jq 'select(.state == "OPEN") | .url' 2>/dev/null)
if [ -n "$url" ]; then
  gh pr edit "$url" --title "$STEPRAIL_PULL_REQUEST_TITLE" --body-file "$STEPRAIL_PULL_REQUEST_BODY_FILE" >/dev/null
  echo "$url"
else
  gh pr create --head "$STEPRAIL_ISSUE_BRANCH" --base "$STEPRAIL_BASE_BRANCH" \
    --title "$STEPRAIL_PULL_REQUEST_TITLE" --body-file "$STEPRAIL_PULL_REQUEST_BODY_FILE"
fi
'''
```

| 변수 | 값 |
| --- | --- |
| `STEPRAIL_PULL_REQUEST_TITLE` | 에이전트가 저장소의 규칙대로 쓴 제목 |
| `STEPRAIL_PULL_REQUEST_BODY_FILE` | 에이전트가 쓴 본문(Markdown)을 담은 파일 |
| `STEPRAIL_ISSUE_KEY` | 이슈 키, 예컨대 `APP-12` |
| `STEPRAIL_ISSUE_BRANCH` | 이슈 브랜치 `steprail/<이슈 키>` |
| `STEPRAIL_BASE_BRANCH` | 기준 브랜치, 예컨대 `main`이나 프로젝트가 고정한 `develop` |

- 단계 도구는 모든 검사를 돌리고 브랜치를 push한 뒤에 명령을 돌린다. 커밋하지 않은 변경이 있거나, 검사나 push가 실패하면 명령을 돌리지
  않는다.
- 명령은 checkout의 루트에서 돌고, forge의 로그인은 세션을 연 사람의 것을 쓴다. 명령이 실패하면 그 출력은 에이전트에게만 돌려준다.
- 명령이 낸 주소는 이슈에 댓글로 남는다. Multica 워크스페이스에 GitHub App이나 VCS 연결이 있으면, Multica는 브랜치 이름의 이슈 키로 풀
  리퀘스트를 이슈에 잇는다. 병합되면 이슈를 워크스페이스가 정한 status로 옮긴다.
- Steprail은 풀 리퀘스트를 병합하지 않고, 이슈의 status도 옮기지 않는다.

## 플랜과 승인 선언하기

다른 사람이 승인한 플랜으로만 단계를 커밋하게 하려면 승인을 선언한다.

```toml
[approval]
plan = "another_member"
```

- 에이전트는 첫 단계 전에 `post_plan`으로 플랜을 이슈에 올린다. 플랜 리비전은 이슈의 댓글이다. 두 번째 리비전부터는 이전 리비전과의
  차이를 diff로 함께 보인다.
- 승인이 필요하면 단계 도구가 이슈를 backlog로 옮긴다. 세션을 연 사람이 아닌 워크스페이스의 member가 플랜을 읽고 이슈를 backlog에서
  `todo`나 `in_progress`처럼 끝나지 않은 status로 옮기면 승인된다. 세션을 연 사람 자신의 이동은 승인이 아니다. 에이전트가 같은 신원으로
  흉내 낼 수 있기 때문이다. 같은 까닭으로, 이 세션이 올린 플랜은 일을 Multica 실행에 넘겨도 세션을 연 사람의 이동으로 승인되지 않는다.
- 승인 뒤에 플랜 댓글을 고치거나, 이슈 설명을 바꾸거나, 이슈를 backlog로 되돌리면 승인이 무효가 된다. 그러면 새 리비전을 올려 다시
  승인받는다. 댓글을 고친 플랜을 그대로 승인하려면, 세션을 연 사람이 아닌 member가 이슈를 backlog로 옮겼다가 다시 꺼낸다. 리뷰어가
  댓글에 반응을 다는 것은 승인에 영향을 주지 않는다.
- 플랜 리비전 댓글의 `steprail` 코드 블록은 단계 도구가 그 댓글을 리비전으로 알아보는 표지다. 댓글을 고칠 때 이 블록을 지우면 그
  리비전은 없는 것이 되고, 그 앞의 리비전이 최신이 된다.
- 승인을 선언하지 않은 저장소에서도 플랜 리비전은 팀에 플랜을 보이는 기록으로 쓴다.

## 진행 중인 작업과 맞추기

같은 Multica 프로젝트에서 다른 사람이나 에이전트가 하는 일과 어긋나지 않도록, 에이전트는 플랜을 쓰기 전에 진행 중인 작업을 읽는다.

- `list_work_in_flight`는 같은 프로젝트에서 끝나지 않은 다른 이슈를 보인다. 겹치는 이슈는 몇 건이든 모두 보이고, 겹치지 않는 이슈는 모두 합쳐 20건이 될 때까지 보인다. 이슈마다 status, 우선순위, 담당, 끝나지 않은 차단
  이슈, 최신 플랜 리비전, 그 이슈의 브랜치가 바꾼 경로를 보인다. 이 checkout이 바꾼 경로와 겹치는 이슈가 먼저 온다.
- 이 이슈가 기다리는 이슈와 이 이슈를 기다리는 이슈 가운데 다른 프로젝트에 있는 끝나지 않은 것도 그 아래에 최신 플랜 리비전과 함께
  보인다. 다른 저장소의 일일 수 있으므로 바꾼 경로는 보이지 않는다.
- 다른 이슈의 경로는 원격에 push된 `steprail/<이슈 키>` 브랜치에서 읽는다. push하지 않은 이슈의 경로는 모른다고 보인다.
- 에이전트는 플랜이 기대는 이슈, 충돌할 수 있는 이슈, 같은 일일 수 있는 이슈를 메모와 함께 `post_plan`에 적는다. 리비전의 "관련 작업" 칸에 그 이슈의 링크와
  메모가 실린다. 같은 프로젝트의 이슈가 아니어도 된다.
  - 기대는 이슈는 이 이슈의 차단 이슈로 걸린다. Multica는 차단 이슈가 끝나기 전에는 이 이슈를 맡은 에이전트의 실행을 시작하지 않는다.
    로컬 세션의 일은 막지 않는다.
  - 충돌할 수 있는 이슈에는 이 이슈와 리비전을 가리키고 메모를 담은 댓글이 달린다. 에이전트를 멘션하지 않으므로 그 댓글은 실행을 시작하지
    않는다.
  - 같은 일일 수 있는 이슈(원본)에도 같은 댓글이 달린다. 리비전의 첫 부분은 같은 일이면 이 이슈를 원본의 중복으로 닫는 법을 적는다.
    이슈 메뉴의 "중복으로 표시"나 `multica issue status <이 이슈> cancelled --duplicate-of <원본>`이다. 같은 일인지는 사람이 정하고,
    Steprail은 이슈를 닫지 않는다.
  - 같은 프로젝트의 최상위 이슈 가운데 제목이 같은 끝나지 않은 이슈가 있으면 Multica가 `create_issue`를 거절하고 그 이슈를 알린다.
    대소문자와 공백의 차이는 같은 제목으로 보고, triage에 있는 이슈는 세지 않는다. 같은 일이면 에이전트가 그 이슈를 `open_issue`로
    이어받는다. 거절되지 않았다고 같은 일을 하는 이슈가 없는 것은 아니다.
  - 관계는 그것을 처음 적은 리비전에서 한 번만 Multica에 남는다. 다음 리비전에서 기대는 관계를 빼도 걸어 둔 차단 관계는 남는다. 같은
    관계를 사람이 손으로 걸었을 수 있기 때문이다. 필요하면 `multica issue update <이 이슈> --remove-blocked-by <그 이슈>`로 뺀다.
- 단계 보고는 이 브랜치와 다른 이슈의 브랜치가 함께 바꾼 경로를 이슈별로 싣는다. 겹침은 아무것도 막지 않는다. 같은 파일을 바꿔도 같은
  동작을 건드리지 않는 경우가 많고, 실제 충돌은 병합할 때 git이 드러낸다.
- 승인을 선언한 저장소에서는 관계만 바뀌어도 새 리비전이므로 다시 승인받는다. 리비전의 "바뀐 것" 칸이 더한 관계와 뺀 관계를 보인다.

## 일하는 흐름

| 하려는 일 | 세션에 하는 말의 예 | 단계 도구가 하는 일 |
| --- | --- | --- |
| 다듬은 요구사항을 이슈로 올린다 | "이 내용으로 이슈를 만들어 줘" | `create_issue`: 이슈를 만든 뒤, 지금의 커밋에서 브랜치 `steprail/<이슈 키>`를 만들어 옮긴다. 어느 Multica 프로젝트에 올릴지 분명하지 않으면 에이전트가 묻는다 |
| 남이 쓴 이슈를 이어받는다 | "APP-12를 이어받아" | `open_issue`: 이슈와 상위 이슈, 끝나지 않은 차단 이슈, 최근 댓글을 읽는다. 그 이슈의 브랜치가 이 checkout이나 원격에 있으면 그것으로, 없으면 새로 만들어 옮긴다. 다른 PC나 Multica 실행이 push한 단계가 있으면 받아서 잇고, 이 checkout의 브랜치와 갈라져 있으면 옮기지 않는다 |
| 다른 작업을 살핀다 | "진행 중인 다른 작업과 겹치는지 봐 줘" | `list_work_in_flight`: 같은 프로젝트에서 끝나지 않은 다른 이슈의 플랜과 바뀐 경로, 차단 관계로 이어진 다른 프로젝트 이슈의 플랜을 보인다 |
| 워크스페이스에서 걸린 일을 찾는다 | "지금 승인을 기다리거나 멈춘 일이 뭐야?" | `list_work_in_flight`(`scope: workspace`): 모든 프로젝트에서 승인되지 않은 플랜, 멈춘 실행, 다른 이슈를 기다리는 이슈를 보인다. 문서로 올리는 법은 [work-in-flight.md](work-in-flight.md)에 있다 |
| 플랜을 올린다 | "이 플랜을 이슈에 올려 줘" | `post_plan`: 플랜을 다음 플랜 리비전으로 올리고, 새로 적은 관계를 차단 관계와 댓글로 남긴다. 승인을 선언한 저장소에서는 이슈를 backlog로 옮긴다 |
| 단계를 마친다 | "여기까지를 한 단계로 마쳐" | `finish_step`: 단계마다 도는 검사를 돌리고, 모두 지나면 바뀐 파일을 모두 커밋해 push하고, 이슈에 단계 보고를 남긴다. 승인을 선언한 저장소에서는 최신 플랜 리비전이 승인되기 전에는 커밋하지 않고, 누가 무엇을 해야 하는지 돌려준다 |
| 리뷰에 넘긴다 | "PR 열어 줘" | `open_pull_request`: 모든 검사를 돌리고 push한 뒤, 저장소의 명령으로 풀 리퀘스트를 열거나 고친다. 이슈에는 리뷰어가 볼 검토 요약을 남긴다. 풀 리퀘스트의 주소, 기준 커밋 뒤의 커밋과 각 단계의 플랜 리비전, 최신 플랜의 승인, 마지막 단계 보고가 사진을 어떻게 남겼는지, 검사가 담긴다 |
| 다음 날 이어서 한다 | 같은 브랜치에서 세션을 연다 | 브랜치 이름으로 이슈에 이어진 채 시작한다 |

- 단계의 제목은 커밋 제목이 된다. 저장소의 커밋 규칙과 훅이 그대로 적용되고, 훅이 거부하면 커밋하지 않는다.
- 저장소의 규칙이 트레일러(`Signed-off-by`, `Co-authored-by` 같은 것)를 요구하면 에이전트가 그것을 `finish_step`에 따로 넘긴다.
  단계 도구는 그것을 Steprail의 트레일러 뒤, 메시지의 마지막 문단에 쓴다. 요약에 쓴 트레일러 모양의 줄은 본문에 남으므로 훅이 읽지 않는다.
- 검사가 실패하면 커밋하지 않고, 실패한 검사의 출력을 에이전트에게 돌려준다. 그 출력은 비밀을 담을 수 있으므로 이슈에 올리지 않는다.
- 로컬 세션에는 Steprail이 샌드박스를 걸지 않으므로 에이전트가 직접 커밋할 수도 있다. 단계 도구는 그 커밋을 막지 않는다. 대신 다음 단계
  보고에 단계 도구 밖에서 만든 커밋으로 적는다.

## 여러 세션을 나란히 돌리기

오케스트레이터 에이전트 하나가 로드맵을 조율하고, herdr 같은 도구로 작업 세션 여럿을 나란히 돌릴 수 있다. Claude Code와 Codex를 섞어도
된다.

- 작업 세션 하나에 이슈 하나, worktree 하나, CLI 프로세스 하나를 둔다. 단계 도구는 CLI를 띄운 폴더의 checkout만 다루고, `finish_step`은
  그 checkout의 바뀐 파일을 모두 커밋한다. 두 세션이 checkout 하나를 나눠 쓰면 한 단계에 두 일이 섞인다. 그래서 한 세션의 단계 도구가 쓰는
  동안 같은 checkout의 다른 세션이 부른 쓰기 도구는 거절되고, 검사가 도는 사이 파일이 바뀌면 `finish_step`은 커밋하지 않는다.

  ```bash
  git worktree add --detach ../app-APP-12
  ```

- 작업 세션은 단계 도구를 실행 플래그로 붙여 띄운다. 새 worktree는 새 폴더라 Codex의 신뢰와 Claude Code의 서버 승인을 다시 물을 수 있는데,
  플래그로 붙이면 묻지 않는다.

  ```bash
  claude --mcp-config .mcp.json --allowedTools mcp__steprail
  codex -c 'mcp_servers.steprail.command="steprail"' -c 'mcp_servers.steprail.args=["mcp"]' \
    -c 'mcp_servers.steprail.tool_timeout_sec=86400' -c 'mcp_servers.steprail.default_tools_approval_mode="approve"' \
    -c 'mcp_servers.steprail.env_vars=["SSH_AUTH_SOCK","HTTPS_PROXY","HTTP_PROXY","NO_PROXY","https_proxy","http_proxy","no_proxy"]'
  ```

- 로드맵은 Multica에 세운다. `multica issue create --parent <상위 이슈> --stage <N>`이 단계가 있는 하위 이슈를 만들고, `multica issue update
  <이슈> --blocked-by <다른 이슈>`가 기다림을 건다. `create_issue`는 부른 세션을 새 이슈의 브랜치로 옮기므로 작업 세션에서만 쓴다.
  오케스트레이터가 진행을 볼 때는 `list_work_in_flight`를 `scope: workspace`로 부른다.
- 작업 세션에 바로 말하려면 그 창에 쓴다. 이슈 댓글은 팀이 볼 기록으로 남고, 작업 세션의 에이전트에게는 다음 단계 경계에 닿는다.
- 작업 세션이 올린 플랜은 그 사람이 올린 것이라, 승인은 다른 member가 한다. 그 사람의 로그인으로 도는 오케스트레이터가 이슈를 옮기면
  Multica에는 그 사람이 옮긴 것으로 남는다. 맡긴 실행의 플랜이라면 그것이 승인이 되므로, 오케스트레이터에게 승인을 맡길지는 팀이 정한다.
- 서브에이전트는 같은 이슈 안에서 쓴다. 서브에이전트는 부모 세션의 단계 도구를 함께 쓰는 것으로 보이므로, 다른 이슈는 다른 작업 세션에
  맡긴다.
- 단계 보고는 그 단계를 마친 에이전트 CLI를 적고, Claude Code 세션이면 표지에 세션 id(`session=`)를 적는다. 그 id는 Claude Code가
  OpenTelemetry로 내보내는 `session_id`와 같아, 팀의 관측 시스템에서 그 세션의 사용량을 찾을 수 있다. Codex는 세션 id를 주지 않는다.

## 지켜보고 방향 바꾸기

다른 기계의 팀원은 Multica에서 그 이슈를 본다. 단계 보고에는 단계의 제목과 요약, 커밋과 브랜치, 그 단계가 기댄 플랜 리비전과 승인한 사람,
지난 검사, push 여부, 단계를 마친 에이전트 CLI, 다른 이슈의 브랜치와 겹치는 경로가 담기고, 세션을 연 사람의 이름으로 남는다.

팀원이 이슈에 단 댓글은 세션의 에이전트가 다음에 `post_plan`, `finish_step`, `open_pull_request`를 부를 때 함께 받는다. 마지막 플랜
리비전, 단계 보고, 검토 요약 뒤에 달린 댓글 가운데 그 세션이 아직 보지 않은 것이다. 에이전트는 받은 댓글을 세션의 사람에게 알리고, 일을
바꾸는 요청은 그 사람이 정할 때까지 따르지 않는다. 단계 도구가 그 사람의 이름으로 커밋하고 push하기 때문이다.

- 단계 중간에 단 댓글은 그 단계가 끝날 때 닿고, 세션이 쉬고 있으면 사람이 다시 일을 시킬 때 닿는다. 서두를 일이면 세션의 사람에게 직접
  알린다.
- 승인을 선언한 저장소에서 플랜을 고치게 하려면, 승인하지 않고 고칠 점을 댓글로 단다. 다음 `finish_step`이 승인이 없다는 이유와 그 댓글을
  함께 돌려준다.
- 고친 댓글은 다시 전해지지 않는다. 덧붙일 말은 새 댓글로 단다.
