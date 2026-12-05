---
id: steprail-decision-agents-write-outside-the-workdir-where-steprail-toml-declares-or-their-reviewer-allows-and-cannot-read-infrastructure-identities-or-the-multica-sign-in
title: Agents write outside the workdir where steprail.toml declares or their reviewer allows, and cannot read infrastructure identities or the Multica sign-in
status: accepted
created: 2026-11-29
---

# 에이전트는 작업 폴더 밖에서는 steprail.toml이 선언한 곳과 리뷰어가 허락한 곳에만 쓰고, 인프라 신원과 Multica 로그인을 읽지 못한다

## Context

메인테이너가 2026-11-29에 정했다.
[agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md](agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md)가
에이전트는 권한을 묻지 않고 샌드박스 안에서 돈다고 정한 뒤 남은 것은 셋이었다. 작업 폴더 밖에 쓸 경로를 누가
정하는지, push와 병합을 막는 거부 규칙을 더할지, 자격 파일 읽기를 막을지다.

세션은 묻기 전에 두 에이전트 CLI의 공식 문서로 다음을 확인했다.

- Claude Code는 `--settings`로 `allowUnsandboxedCommands: false`를 받으면 샌드박스를 관리자가 정한 것으로 본다. 그러면 저장소의
  `.claude/settings.json`에 있는 `filesystem.allowWrite`, `excludedCommands`, `additionalDirectories`의 쓰기 권한을 무시한다.
  2.1.285부터 그렇다.
- Codex는 신뢰한 프로젝트의 `.codex/config.toml`만 읽는다. 그 신뢰는 사용자 설정에 기록된다.
- 두 에이전트 CLI의 샌드박스는 기본으로 기계 전체를 읽게 둔다. 정한 경로와 환경 변수는 가릴 수 있다.

세션이 물은 것과 메인테이너가 고른 답은 다음과 같다.

1. **작업 폴더 밖의 쓰기 경로를 누가 정하는가.** pnpm store나 `~/.cargo/registry` 같은 도구의 캐시가 그런 경로다. 준비 명령과 검사는
   샌드박스 밖에서 돌므로, 이 경로가 필요한 것은 에이전트가 직접 돌린 명령뿐이다. 저장소가 자기 에이전트 설정에 적는 방식은 위의 두
   사실 때문에 두 에이전트 모두에서 막혀 있다. 보인 답은 저장소의 설정 파일(권장), 실행하는 기계의 소유자, 둘 다였고, 메인테이너는
   저장소의 설정 파일을 골랐다. 그 파일이 `steprail.toml`이다.
2. **push와 병합을 막는 거부 규칙을 더하는가.** 거부 규칙(예: `Bash(git push *)`, `Bash(gh pr merge *)`)은 Claude Code에만 있다. 공식
   문서에 따르면 이 규칙은 흔한 호출만 막고, `sh -c`나 전체 경로로 부르면 지나간다. 샌드박스 안에서는 git 디렉터리에 쓸 수 없어 커밋부터
   되지 않는다.
   - 보인 답: "더하지 않는다 (권장)", "Claude Code에 거부 규칙"
   - 고른 답: "더하지 않는다 (권장)"
3. **자격 파일 읽기를 막는가.** 샌드박스가 쓰기만 제한하고 읽기와 네트워크를 열면, 남이 붙인 참고 자료를 읽은 에이전트가 `~/.ssh`나
   클라우드 자격을 읽어 밖으로 보낼 수 있다. 두 에이전트 모두 넘겨받은 설정으로 정해 둔 경로와 환경 변수를 막을 수 있다. Claude Code는
   셸 명령을 `sandbox.credentials`로, Read 도구를 거부 규칙으로 막고, Codex는 권한 프로필의 deny와 환경 변수 정책으로 막는다. 준비,
   검사, 사진, PR 명령은 에이전트 밖에서 돌므로 영향을 받지 않는다.
   - 보인 답: "정해 둔 자격을 막는다 (권장)", "막지 않는다", "홈 전체 읽기를 막는다"
   - 고른 답: "정해 둔 자격을 막는다 (권장)"

세션은 이어서 이 기계(macOS, Claude Code 2.1.332, Codex 0.172.0)에서 실행해 확인했다. 두 에이전트 CLI의 샌드박스 모두 홈 디렉터리
쓰기는 막았지만 키체인 항목 읽기는 막지 않았다. macOS의 `gh`와 git의 osxkeychain 도우미는 자격을 키체인에 두므로, 자격 파일을 가려도
push와 병합은 막히지 않는다. 두 샌드박스 모두 정한 경로의 읽기와 정한 환경 변수는 가렸다(premises.md의 [Claude Code의 샌드박스](../premises.md#claude-code의-샌드박스)와 [Codex의 샌드박스](../premises.md#codex의-샌드박스)). 그래서
세션은 다시 물었다.

4. **어느 자격을 가리는가.** 처음 고른 목록에는 gh와 git의 자격 파일도 들어 있었다. 그런데 macOS에서는 두 에이전트의 샌드박스
   안에서도 키체인이 읽혔고, gh와 git은 자격을 키체인에 두므로 파일을 막아도 push와 병합은 막히지 않는다. 어느 답을 고르든, 에이전트가
   소유자의 이름으로 승인을 흉내 내지 못하도록 소유자의 로그인 기록은 막는다.
   - 보인 답: "인프라 신원과 로그인 (권장)", "처음 고른 목록 그대로"
   - 고른 답: "인프라 신원과 로그인 (권장)"

가려야 할 소유자의 로그인 기록은 데몬 소유자의 Multica 로그인이다. 2026-11-29에 개념 증명의 프로필에서 확인한
바로는 `~/.multica/profiles/<프로필>/config.json`에 소유자의 개인 토큰(`mul_`)이 있다. Multica의 코드(`resolveActor`)를 읽어 보면
이 토큰으로 한 쓰기는 `member`로 기록된다(premises.md의 [쓰기의 행위자](../premises.md#쓰기의-행위자)). 그래서 이 토큰을 읽은 에이전트는 소유자의 이름으로 이슈의 status를 바꿔 사람의 승인을
흉내 낼 수 있다.

2026-12-05에 [agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md](agents-run-without-permission-prompts-inside-their-sandbox-and-only-edit-files.md)가
샌드박스가 막은 명령의 재실행을 에이전트 CLI의 리뷰어 판정으로 열었다. 그래서 쓰기 경로 밖에도 리뷰어가 허락한 재실행은 쓴다. Codex의
재실행은 가려 둔 신원을 그대로 막고, Claude Code의 재실행은 샌드박스 밖에서 돌아 거부 규칙과 분류기가 막는다.

## Decision

1. **에이전트가 리뷰 없이 작업 폴더와 임시 폴더 밖에 쓸 곳은 저장소 계약 `steprail.toml`의 `[[writable]]`이 선언한다.** 그 밖에는
   에이전트 CLI의 리뷰어가 허락한 재실행만 쓴다. 저장소 계약은 실행의
   브랜치가 아니라 그 브랜치가 갈라져 나온 기준 커밋에서 읽는다. 그래서 에이전트가 `steprail.toml`을 고치고 그 변경이 단계 커밋에
   들어가도, 그 이슈의 실행들은 권한이 넓어지지 않는다.
2. **Steprail은 push와 병합을 막는 거부 규칙을 더하지 않는다.** 에이전트는 작업 폴더의 git 디렉터리에 쓰지 못해 커밋부터 하지 못한다.
   병합을 막는 경계는 forge의 브랜치 보호와, 자격이 가진 권한이다.
3. **에이전트 CLI의 명령과 파일 도구는 인프라 신원과 Multica 로그인을 읽지 못한다.**
   - 셸, 클라우드, 클러스터, 컨테이너 레지스트리, 비밀 저장소의 자격 파일과 환경 변수를 가린다.
   - 두 에이전트 CLI 자신의 로그인 파일과 API 키를 가린다.
   - 데몬 소유자의 Multica 로그인(`~/.multica`)을 가린다.
   - forge와 패키지 저장소의 자격은 열어 둔다. 의존성을 받는 데 쓰이고, macOS에서는 가려도 키체인으로 닿기 때문이다.
   - 실행 토큰(`MULTICA_TOKEN`)은 가리지 않는다. Multica의 에이전트는 이 토큰으로 이슈에 쓰고, Multica는 그 쓰기를 에이전트의 것으로
     기록한다.
   - Codex의 재실행에서도 가린다. Claude Code의 재실행은 샌드박스 밖에서 돌므로 거부 규칙과 분류기가 가린다.

## Consequences

- 저장소는 에이전트가 쓰는 도구의 캐시 경로를 `steprail.toml`에 적는다. macOS와 Linux의 경로가 다르면 둘 다 적는다. 적지 않은 경로에
  쓰려던 명령은 리뷰어가 허락한 재실행으로만 돌고, 고친 `steprail.toml`이 기준 브랜치에 들어간 뒤의 실행부터 리뷰 없이 열린다.
- 연 캐시는 소유자의 다른 실행과 같이 쓰는 캐시다. 에이전트가 캐시를 망가뜨리면 소유자의 다른 실행도 영향을 받는다.
- 에이전트가 kubectl, 클라우드 CLI, ssh, terraform을 소유자의 신원으로 쓰지 못한다. 그런 일이 필요한 단계는 실패한다. Claude Code의
  재실행에서는 이 프로그램들이 자기 자격을 스스로 읽으므로 분류기의 판정에 맡겨진다.
- 에이전트는 Multica에 실행 토큰으로 닿는다. 소유자의 개인 토큰 파일은 읽지 못하지만, 키체인이나 브라우저처럼 가리지 않은 곳에서 소유자의
  세션을 꺼내는 의도적인 시도는 막지 못한다.
- 에이전트는 소유자의 forge 권한으로 push하거나 병합할 수 있다. 이것을 막는 것은 forge의 보호다.

## Alternatives

- **데몬 소유자가 기계마다 쓰기 경로를 정한다.** 사람마다 저장소 도구의 캐시를 알아내 적어야 하고, 같은 이슈가 기계에 따라 되기도 하고
  실패하기도 한다.
- **저장소와 소유자가 둘 다 정한다.** 경로를 정하는 곳이 둘이 되어, 막힌 단계에서 어느 쪽을 고칠지 따져야 한다.
- **Claude Code에 push와 병합의 거부 규칙을 더한다.** 우회할 수 있는 규칙이 경계처럼 보이고, Codex에는 같은 장치가 없다.
- **자격을 가리지 않는다.** 소유자가 보지 않는 동안 에이전트가 소유자의 클러스터와 클라우드에 작용할 수 있고, 소유자의 이름으로
  승인할 수 있다.
- **홈 디렉터리 전체의 읽기를 막고 필요한 곳만 연다.** 툴체인과 캐시까지 하나하나 열어야 해서, 처음 도입하면 단계가 계속 실패한다.
- **forge 자격까지 가린다.** Linux에서는 push와 private git 의존성 받기가 함께 막히고, macOS에서는 키체인 때문에 막히지 않는다. 같은
  이슈가 OS에 따라 다르게 동작한다.

## What would reopen it

- 사람마다 캐시 경로가 달라, `steprail.toml`의 경로로는 단계가 자주 막힐 때.
- 에이전트가 가린 목록 밖의 자격으로 바깥 시스템에 작용한 일이 생길 때.
- 에이전트가 소유자의 Multica 신원으로 행동한 일이 생길 때.
- 에이전트의 샌드박스가 키체인을 가릴 수단을 낼 때.
