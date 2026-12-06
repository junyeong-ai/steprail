# 저장소 계약 쓰기

저장소가 `steprail.toml`에 선언하는 것이다. 단계 도구와 래퍼는 이 계약대로 검사를 돌리고, 사진을 찍고, 풀 리퀘스트를 열고, 승인을
판정한다. 형식은 `contracts/steprail-toml.v0.schema.json`이고, 에이전트는 같은 스키마를 단계 도구의 리소스(`steprail://contracts/<파일>`)에서
읽는다. 설치한 버전이 읽는 스키마는 `steprail schema steprail-toml.v0.schema.json`이 출력하고, `steprail schema`는 그 버전이 아는
공개 계약의 스키마를 모두 나열한다.

계약은 기준 커밋에서 읽는다. 그래서 브랜치에서 고친 `steprail.toml`은 그 변경이 기준 브랜치에 들어간 뒤 그 커밋에서 시작한 브랜치부터
적용되고, 실행이 고친 계약은 그 실행에 아무것도 넓히지 않는다. 기준 브랜치에 들어가기 전에도 단계 도구는 커밋하거나 풀 리퀘스트로 넘길
`steprail.toml`을 읽어 보고, 읽지 못하거나 일반 파일이 아니면 커밋하지 않는다.
단계 도구 밖의 커밋으로 읽히지 않는 계약이 기준 브랜치에 들어가면, 그 커밋에서 시작한 브랜치에서는 단계 도구가 커밋하지 않고 실행도
시작되지 않는다. 그때는 기준 브랜치에서 단계 도구 없이 계약을 고치고, 그 브랜치를 고친 커밋 위로 rebase하거나 고친 커밋을 병합한다.

## 저장소에 들이기

Steprail을 처음 들이는 저장소는 그 일 자체를 이슈 하나로 한다. 그러면 계약이 팀의 리뷰를 거쳐 들어가고, 단계 도구가 그 계약을 읽어 본
뒤에 커밋한다.

1. [등록 파일](local-sessions.md#저장소에-등록하기)(`.mcp.json`, `.codex/config.toml`)을 커밋하지 않은 채 두고 세션을 다시
   연다. Codex는 처음 한 번 그 저장소를 신뢰한다.
2. "이 저장소에 Steprail을 들이는 이슈를 만들어 줘"처럼 이슈를 만든다.
3. 저장소의 검사와 풀 리퀘스트 명령, 플랜 승인 여부를 알려 주고 `steprail.toml`을 쓰게 한다. 등록 파일도 이 이슈에서 함께
   커밋한다고 말한다. 말하지 않으면 에이전트가 그 파일을 시키지 않은 변경으로 보고 커밋에서 뺄 수 있다. 에이전트는
   `steprail.toml`과 `pictures.json`의 형식을 단계 도구의 리소스(`steprail://contracts/<파일>`)에서 읽는다. 그 내용은 이 저장소의
   `contracts/`와 같다.
4. 단계를 마치게 한다. 단계 도구가 계약을 읽지 못하면 커밋하지 않고, 어디가 잘못됐는지 에이전트에게 돌려준다. 기준 커밋에 아직
   계약이 없으므로 이 단계에서 도는 검사는 없다.
5. 기준 커밋에 아직 `[pull_request]` 명령이 없으므로 풀 리퀘스트는 사람이 연다. 병합되면 그 커밋에서 시작한 브랜치부터 계약이
   적용된다.

## 검사 선언하기

단계 도구는 기준 커밋의 `steprail.toml`에서 검사를 읽어 차례로 돌린다. 모든 검사가 0으로 끝나야 커밋한다. 파일이 없으면 검사 없이 커밋한다.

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

## 호스트 명령 선언하기

맡긴 실행의 샌드박스는 브라우저처럼 자식 프로세스에 시스템 서비스를 넘기는 프로그램과, 로그인이 가려진 에이전트 CLI를 막는다. 그런 일을
에이전트가 단계 도중에 돌려 보게 하려면 호스트 명령으로 선언한다. 에이전트가 `run_host_command`로 이름을 부르면, 단계 도구가
checkout의 루트에서 샌드박스 밖으로 `sh -c`로 돌리고 끝난 모양과 출력의 끝을 돌려준다. 검사처럼 기준 커밋의 계약에서 읽고, 인자는
받지 않는다. 그래서 브랜치가 명령을 바꾸지 못하고, 에이전트는 이름만 고른다.

```toml
[[host_commands]]
name = "e2e"
run = "npm run test:e2e"
timeout = "30m"

[[host_commands]]
name = "review"
run = "scripts/review"
```

호스트 명령은 검사처럼 데몬 소유자나 사람의 기계에 있는 자격으로 checkout의 지금 작업을 돌린다. 리뷰어가 판정하는 샌드박스 밖
재실행과 달리 판정 없이 늘 돈다. 같은 명령이 단계를 막는 검사이기도 하면 `[[checks]]`에도 따로 선언한다.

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
| `STEPRAIL_ISSUE_BRANCH` | 이슈 브랜치: 이슈가 기록한 브랜치이고, 기본은 `steprail/<이슈 키>` |
| `STEPRAIL_BASE_BRANCH` | 기준 브랜치, 예컨대 `main`이나 프로젝트가 고정한 `develop` |

- 단계 도구는 모든 검사를 돌리고 브랜치를 push한 뒤에 명령을 돌린다. 커밋하지 않은 변경이 있거나, 검사나 push가 실패하면 명령을 돌리지
  않는다.
- 명령은 checkout의 루트에서 돌고, forge의 로그인은 세션을 연 사람의 것을 쓴다. 명령이 실패하면 그 출력은 에이전트에게만 돌려준다.
- 명령이 낸 주소는 이슈에 댓글로 남는다. Multica 워크스페이스에 GitHub App이나 VCS 연결이 있으면, Multica는 브랜치 이름의 이슈 키로 풀
  리퀘스트를 이슈에 잇는다. 병합되면 이슈를 워크스페이스가 정한 status로 옮긴다.
- Steprail은 풀 리퀘스트를 병합하지 않는다. 로컬 세션에서는 풀 리퀘스트를 열거나 고친 뒤 이슈를 `in_review`로 옮긴다([이슈의 status](local-sessions.md#이슈의-status)).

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

## 요구사항 출처 선언하기

요구사항을 이슈 설명이 아니라 저장소의 파일에 두면, 그 파일을 읽는 명령을 선언한다. 플랜 리비전이 이슈 설명과 함께 그 파일에 묶인다.

```toml
[requirements]
run = 'git show "$STEPRAIL_BASE_BRANCH_HEAD:docs/requirements/$STEPRAIL_ISSUE_KEY.md"'
on_change = "refuse"
```

- 명령은 이 이슈가 답할 요구사항을 출력한다. 단계 도구는 그 출력 전체의 SHA-256을 다이제스트로 쓰고, 플랜 리비전에 기록한다. 어느 파일을
  어떻게 읽을지는 저장소가 정한다.
- 단계 도구는 기준 브랜치를 원격에서 새로 받은 뒤 명령을 돌리고, 받은 기준 브랜치의 커밋을 `STEPRAIL_BASE_BRANCH_HEAD`로 준다. 명령은
  이 checkout의 파일이 아니라 그 커밋에서 읽는다. 그래야 다른 사람이 고쳐 기준 브랜치에 넣은 요구사항을, 이 브랜치에 병합하기 전에 본다.
  `STEPRAIL_ISSUE_KEY`, `STEPRAIL_ISSUE_BRANCH`, `STEPRAIL_BASE_BRANCH`도 함께 받는다.
- 다이제스트가 최신 플랜 리비전의 것과 다르면, 이슈 설명이 바뀌었을 때처럼 그 리비전의 승인이 무효가 된다. 출처를 선언하기 전에 올린
  리비전도 그렇다.
- `on_change`가 그다음을 정한다. `report`(기본)는 단계를 커밋하고, 답과 단계 보고, 검토 요약에 출처가 바뀌었다고 적는다. `refuse`는
  지금의 출처에 답하는 플랜 리비전을 올리기 전까지 단계를 커밋하지 않고 풀 리퀘스트도 열지 않는다. 플랜이 그대로여도 다시 올리면 새
  리비전이 된다.
- 명령이 실패하거나 `timeout`(기본 10분)을 넘기면, 출처가 필요한 도구는 그 출력을 에이전트에게 돌려주고 거절한다.
- 워크스페이스의 진행 중인 작업은 다른 저장소의 명령을 돌리지 않으므로, 승인을 판정할 때 출처를 비교하지 않는다.

## 범위와 스냅숏 선언하기

범위는 [`steprail publish`](local-sessions.md#push-전의-작업-게시하기)가 이슈의 스냅숏에 싣는 이름이고, 저장소가 정한다. 범위를 내는
명령을 선언한다.

```toml
[scopes]
run = "scripts/scopes"
timeout = "30s"
prefixes = ["api:", "unit:payments/"]
```

- 명령은 바뀐 경로를 한 줄에 하나씩 stdin으로 받고, `STEPRAIL_ISSUE_KEY`, `STEPRAIL_ISSUE_BRANCH`, `STEPRAIL_BASE_BRANCH`,
  `STEPRAIL_BASE_COMMIT`을 받는다. 기준 커밋은 게시가 경로를 센 커밋이고 스냅숏이 기록하는 커밋이므로, 기준에 견준 사실은 그 커밋으로 읽는다.
  범위를 한 줄에 하나씩 출력한다. 범위는 공백이 없는 문자열이다. 이름에 줄바꿈(LF, CR)이 든 경로는 두 경로로 읽히므로 명령에 넘기지
  않고, 게시의 출력이 그 수를 알린다. 스냅숏에는 그 경로도 그대로 실린다.
- 경로에서 끌어낼 수도 있고, 저장소의 플랜 파일에 선언한 것을 읽을 수도 있다. 플랜 파일을 읽으면 편집하기 전에 범위가 보인다.
- 명령이 실패하면 아무것도 쓰지 않는다.
- `prefixes`는 범위가 시작할 수 있는 접두다. 명령이 그 어느 것으로도 시작하지 않는 범위를 내면, 게시는 브랜치 기록, 범위 알림,
  스냅숏 가운데 아무것도 쓰지 않고 그 범위를 알리며 실패한다. 명령은 작업 트리에서 돌므로 브랜치가 고칠 수 있지만, 접두는 기준 커밋의
  계약에서 읽으므로 브랜치가 넓힌 접두는 기준 브랜치에 들어간 뒤에야 쓰인다. 선언하지 않으면 어떤 범위든 싣는다.
- 경로 이름을 이슈를 볼 수 있는 모든 사람에게 내보이면 안 되는 저장소는 계약으로 스냅숏에서 경로를 뺀다. 스냅숏은 바뀐 경로의 수와
  범위만 싣고, 다른 이슈는 이 이슈가 push한 뒤에야 경로를 겹침에 센다. 계약은 기준 커밋에서 읽으므로 브랜치 하나가 혼자 경로를
  내보낼 수 없다.

  ```toml
  [snapshot]
  paths = "withheld"
  ```
- 기준 커밋의 계약에 `[scopes]`가 없으면, 스냅숏은 범위 명령이 없어 범위를 내지 않았다고 싣는다. 계약을 들이기 전에 갈라진 브랜치는
  기준 브랜치를 병합하거나 그 위로 rebase할 때까지 그렇다. 진행 중인 작업은 그 이슈를 "범위 명령 없음"으로 보인다.

## 로드맵 선언하기

로드맵을 저장소의 git에 두는 저장소는 그 항목을 내는 명령을 선언한다. [`steprail roadmap`](local-sessions.md#로드맵을-보드에-두기)이
항목마다 시작 전 이슈를 하나씩 맞춘다. 로드맵이 따로 없는 저장소는 선언하지 않는다. 그런 저장소의 로드맵은 Multica의 이슈다.

```toml
[roadmap]
run = "scripts/roadmap-items"
timeout = "1m"
```

- 명령은 기준 브랜치를 원격에서 새로 받은 뒤 checkout의 루트에서 돈다. 받은 커밋은 `STEPRAIL_BASE_BRANCH_HEAD`로, 기준 브랜치의
  이름은 `STEPRAIL_BASE_BRANCH`로 받는다. 로드맵은 그 커밋에서 읽는다(`git show "$STEPRAIL_BASE_BRANCH_HEAD:<경로>"`). 이 선언도 그
  커밋의 계약에서 읽으므로, 브랜치가 고친 명령은 기준 브랜치에 들어간 뒤에야 쓰인다.
- 표준 입력으로는 Steprail이 끝나지 않은 이슈로 두고 있는 항목의 키를 한 줄에 하나씩 받는다.
- 표준 출력으로는 공개 계약 `steprail-roadmap-items.v1`을 낸다(`steprail schema steprail-roadmap-items.v1.schema.json`). 맨 위의 `version`은
  1이다.
  - 로드맵이 계획하는 항목마다 `planned`로 `key`, `title`, `source`(원본의 http나 https 주소)를 내고, 고를 수 있는 `summary`(Markdown),
    `scopes`, `refs`를 더한다.
  - 받은 키 가운데 로드맵이 더는 계획하지 않는 것마다 `done`(끝남), `dropped`(철회), `unknown`(모름) 가운데 하나를 `key`와 함께 낸다.
    끝난 계획이 파일에서 사라지는 저장소는 git 이력에서 끝남과 철회를 가린다. 가리지 못하면 `unknown`으로 답한다. 그러면 이슈를 닫지 않고,
    사람에게 닫아 달라는 댓글을 한 번 단다. 항목을 브랜치 여럿이 나눠 맡았으면(`work start --parent`) 하위 이슈가 모두 끝날 때 Steprail이
    닫는다. 일정이 없어져 계획에서 뺀 항목도 `unknown`이다.
- 무엇을 항목 하나로 낼지는 저장소가 정한다. 시작할 수 있는 일 하나를 항목 하나로 두기를 권한다. 키는 공백 없는 글이고 항목을 끝까지
  가리킨다. 계획에서 빠졌다가 같은 키로 돌아온 항목은 같은 항목이므로, Steprail은 그 이슈를 다시 쓴다. 키를 바꾸면 새 키로 새 이슈가
  생기므로, 옛 키에는 `dropped`나 `unknown`으로 답한다.
- `scopes`는 항목 이슈의 예정 범위가 되므로, `[scopes]`가 `prefixes`를 두면 그 가운데 하나로 시작해야 한다.
- `refs`는 저장소의 도구가 항목을 아는 다른 이름이다. 공백 없는 글이다. 브랜치에서 계획의 slug만 아는 도구는 그 slug를 `refs`에 넣고,
  `steprail work start --parent <slug>`로 그 항목 아래에 일을 붙인다.
- 명령이 실패하거나, 형식에 맞지 않는 것을 내거나, 받은 키 가운데 하나라도 답하지 않으면 아무것도 쓰지 않는다.

```json
{"version": 1, "items": [
  {"state": "planned", "key": "sign-in", "title": "로그인", "source": "https://example.com/acme/app/blob/main/ROADMAP.md#sign-in",
   "summary": "이메일로 로그인한다.", "scopes": ["api:auth"], "refs": ["plan-auth"]},
  {"state": "done", "key": "export"}
]}
```

## 브랜치 사실 선언하기

브랜치의 일이 어디에 있는지 git에서 계산하는 저장소는, 브랜치마다 그것을 내는 명령을 선언한다. `steprail branches`가 브랜치마다 그 이슈를
`steprail work`의 동사와 같은 규칙으로 맞춘다. 저장소의 도구가 그때그때 동사를 부르는 저장소는 선언하지 않는다.

```toml
[branches]
run = "scripts/branch-facts"
timeout = "1m"
```

- 명령은 기준 브랜치를 원격에서 새로 받은 뒤 checkout의 루트에서 돈다. `STEPRAIL_BASE_BRANCH_HEAD`와 `STEPRAIL_BASE_BRANCH`를 받는다.
  이 선언도 그 커밋의 계약에서 읽는다.
- 표준 입력으로는 이 저장소의 끝나지 않은 이슈가 기록한 브랜치를 한 줄에 하나씩 받는다.
- 표준 출력으로는 공개 계약 `steprail-branches.v1`을 낸다(`steprail schema steprail-branches.v1.schema.json`). 맨 위의 `version`은 1이고,
  받은 브랜치마다 `branch`와 `state` 하나를 낸다.
  - `working`(`in_progress`), `review`(`in_review`, `round`와 `pull_request`를 고를 수 있다), `waiting`(`blocked`, `message`가 있어야 하고
    `on`의 이슈 키는 blocker가 된다), `landed`(스냅숏과 범위 알림을 거두고 `done`, `pull_request`를 고를 수 있다), `dropped`(같이 거두고
    `cancelled`) 가운데 하나다. 모두 `message`(한 줄)와 `commit`을 고를 수 있고, 같은 동사처럼 댓글에 실린다.
  - 이 checkout이 모르는 브랜치나 판정하지 못한 브랜치는 `unknown`으로 답한다. 그 이슈에는 아무것도 쓰지 않는다. 브랜치가 없다는
    것만으로 `dropped`를 내지 않는다.
- 착지했다는 답은 믿는다. 착지 판정은 신호를 아는 저장소가 한다.
- 한 브랜치의 `state`는 한 곳에서만 낸다. 두 checkout이 다르게 답하면 나중에 돈 쪽이 이긴다. 그 브랜치를 모르는 checkout은 `unknown`으로
  답한다.
- 명령이 실패하거나, 형식에 맞지 않는 것을 내거나, 받은 브랜치 가운데 하나라도 답하지 않으면 아무것도 쓰지 않는다.

```json
{"version": 1, "branches": [
  {"state": "review", "branch": "feature/reset", "round": 2, "pull_request": "https://example.com/acme/app/pull/12"},
  {"state": "waiting", "branch": "feature/export", "message": "결정 기록의 수락을 기다린다"},
  {"state": "unknown", "branch": "feature/spike"}
]}
```

## 준비 명령과 쓰기 경로 선언하기

준비 명령은 래퍼가 실행의 checkout에서 에이전트를 띄우기 전에 돌리고, 단계 도구가 기준 커밋의 사진을 찍을 임시 worktree에서도
돌린다. 쓰기 경로는 래퍼가 실행의 샌드박스에 연다. 샌드박스가 무엇을 막는지는 [multica-runs.md](multica-runs.md#샌드박스가-막는-것)에
있다.

```toml
version = 0

# checkout의 루트에서 샌드박스 밖에서, 에이전트가 시작하기 전에 차례로 돈다.
[[setup]]
run = "npm ci"
timeout = "15m"

# 에이전트의 명령이 작업 폴더와 임시 폴더 밖에서 쓸 수 있는 경로. 도구의 캐시 같은 곳이다.
[[writable]]
path = "~/.npm"
```
