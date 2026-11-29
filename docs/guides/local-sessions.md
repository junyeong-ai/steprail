# 로컬 세션에서 단계 도구 쓰기

자기 checkout의 루트에서 연 Claude Code 세션을 Multica 이슈에 잇는 방법이다. 이어진 세션은 단계마다 검사를 지난 커밋을 push하고, 이슈에
단계 보고를 남긴다. 팀은 그 이슈에서 일을 지켜본다.

## 준비

- 이 저장소의 checkout과, 그 `rust-toolchain.toml`이 정한 Rust 툴체인.
- git과 Claude Code.
- `multica` CLI와 그 로그인(`multica login`). 단계 도구는 이 로그인으로 이슈를 만들고 단계 보고를 쓰므로, 보고는 로그인한 사람의 이름으로
  남는다.

## 설치

이 저장소의 checkout에서 설치한다. `steprail`이 `~/.cargo/bin`에 놓인다. 이 저장소를 갱신한 뒤에는 같은 명령으로 다시 설치한다.

```bash
cargo install --path crates/steprail-cli --locked
```

## 저장소에 등록하기

일할 저장소의 루트에 `.mcp.json`을 두고 커밋한다. 그 저장소에서 세션을 열면 Claude Code가 이 서버를 쓸지 한 번 묻는다.

```json
{
  "mcpServers": {
    "steprail": { "command": "steprail", "args": ["mcp"] }
  }
}
```

저장소가 등록하지 않았으면 자기 기계에서만 등록한다.

```bash
claude mcp add steprail -- steprail mcp
```

단계 도구는 기준 커밋을 HEAD와 `origin/HEAD`의 merge-base로 정한다. clone한 저장소에는 `origin/HEAD`가 있다. 없으면
`git remote set-head origin --auto`로 만든다.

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
기준 커밋에서 읽으므로, 브랜치에서 고친 `steprail.toml`은 그 변경이 기본 브랜치에 들어간 뒤 그 커밋에서 시작한 브랜치부터 적용된다.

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

## 일하는 흐름

| 하려는 일 | 세션에 하는 말의 예 | 단계 도구가 하는 일 |
| --- | --- | --- |
| 다듬은 요구사항을 이슈로 올린다 | "이 내용으로 이슈를 만들어 줘" | `create_issue`: 이슈를 만든 뒤, 지금의 커밋에서 브랜치 `steprail/<이슈 키>`를 만들어 옮긴다. 어느 Multica 프로젝트에 올릴지 분명하지 않으면 에이전트가 묻는다 |
| 남이 쓴 이슈를 이어받는다 | "APP-12를 이어받아" | `open_issue`: 이슈와 최근 댓글을 읽는다. 그 이슈의 브랜치가 이 checkout이나 원격에 있으면 그것으로, 없으면 새로 만들어 옮긴다. 다른 PC나 Multica 실행이 push한 단계가 있으면 받아서 잇고, 이 checkout의 브랜치와 갈라져 있으면 옮기지 않는다 |
| 단계를 마친다 | "여기까지를 한 단계로 마쳐" | `finish_step`: 검사를 돌리고, 모두 지나면 바뀐 파일을 모두 커밋해 push하고, 이슈에 단계 보고를 남긴다 |
| 다음 날 이어서 한다 | 같은 브랜치에서 세션을 연다 | 브랜치 이름으로 이슈에 이어진 채 시작한다 |

- 단계의 제목은 커밋 제목이 된다. 저장소의 커밋 규칙과 훅이 그대로 적용되고, 훅이 거부하면 커밋하지 않는다.
- 검사가 실패하면 커밋하지 않고, 실패한 검사의 출력을 에이전트에게 돌려준다. 그 출력은 비밀을 담을 수 있으므로 이슈에 올리지 않는다.
- 로컬 세션에는 Steprail이 샌드박스를 걸지 않으므로 에이전트가 직접 커밋할 수도 있다. 단계 도구는 그 커밋을 막지 않는다. 대신 다음 단계
  보고에 단계 도구 밖에서 만든 커밋으로 적는다.

## 지켜보기

다른 기계의 팀원은 Multica에서 그 이슈를 본다. 단계 보고에는 단계의 제목과 요약, 커밋과 브랜치, 지난 검사, push 여부가 담기고, 세션을 연
사람의 이름으로 남는다.
