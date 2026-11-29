# Multica 배포의 스모크 시험

`steprail-smoke`는 팀이 운영하는 Multica가 Steprail이 기대는 대로 기록하는지 확인한다. Multica를 올린 뒤, 그 버전에 기대기 전에 돌린다.
에이전트 CLI는 띄우지 않으므로 결과는 매번 같다. 하나라도 어긋나면 0이 아닌 코드로 끝나므로, 배포의 관문에 그대로 걸 수 있다.

## 준비

확인용 워크스페이스에 다음을 고정으로 둔다.

- 데몬 하나. 그 기계의 PATH에 `steprail-smoke`가 있어야 한다. 이 저장소의 checkout에서
  `cargo install --path crates/steprail-cli --locked`로 설치하면 함께 놓인다.
- 그 데몬의 런타임 프로필과, 그 런타임의 에이전트.

  ```bash
  multica runtime profile create --protocol-family claude --command-name steprail-smoke --display-name steprail-smoke
  multica agent create --name steprail-smoke --runtime-id <런타임 id> --model <아무 모델>
  ```

- 저장소 자원이 없는 프로젝트 하나.
- 돌리는 사람은 그 워크스페이스의 guest가 아닌 member이고, 자기 `multica` 로그인으로 돌린다.

## 돌리기

```bash
steprail-smoke --project <프로젝트 id> --agent <에이전트 id>
```

확인용 프로젝트에 이슈를 하나 만들어 그 에이전트에게 맡기고, backlog에서 옮겨 실행을 시작한다. 데몬이 띄운 `steprail-smoke`는 그
실행 안에서 실행 토큰으로 플랜 리비전을 올리고, 1초 뒤에 고치고, 이슈를 backlog로 옮긴다. 실행이 끝나면 이슈를 다시 backlog에서 옮기고
타임라인을 읽어 판정한다. 끝나면 이슈를 취소한다. 실행을 기다리는 시간은 10분까지다.

## 결과

확인마다 `ok` 또는 `FAIL`과 본 값을 한 줄로 쓴다.

- member가 이슈를 backlog에서 옮기면 맡은 에이전트의 실행이 시작되고 완료된다.
- member의 status 변경이 그 사람의 user id와 이름으로 기록된다.
- 실행의 status 변경이 그 에이전트로 기록된다.
- 실행이 쓴 댓글이 그 에이전트로 기록되고, 댓글의 HTML 주석이 그대로 남는다.
- 고친 댓글의 `updated_at`이 `created_at`보다 늦다.
- member가 backlog에서 옮긴 것이 실행의 플랜을 승인하고, 그 member 자신의 로컬 세션에서는 승인이 아니다.
- 확인용 이슈가 취소된다.

플러그인 브리지와 클라우드 노드 토큰은 확인하지 않는다. 그것들이 꺼져 있는지는 배포의 설정값으로 확인한다.
