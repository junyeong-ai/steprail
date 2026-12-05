# git에 남는 승인

상태: 구현, 2026-12-04. 13번 마일스톤이다. 착지한 뒤로 고치지 않는 기록이다. 지금 동작은 [architecture.md](../architecture.md)의 지도가 가리키는 코드가, 형식은
`contracts/steprail-trailers.v0.schema.json`이 말한다. 근거는
[multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md](../decisions/multica-keeps-the-roadmap-and-the-step-tools-gather-the-work-in-flight-for-the-agent-and-the-approver-to-judge.md)의
2026-12-03 Context이고, 승인 자체는
[a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md](../decisions/a-person-approves-by-changing-the-issue-status-which-an-agent-cannot-forge.md)가
정한다.

단계 커밋의 트레일러는 Multica의 id만 담는다. 이슈, 플랜 리비전 댓글, 실행의 id다. 그래서 git만 읽는 사람은 그 커밋이 어느 이슈의 몇 번째
플랜 리비전 아래에서 만들어졌는지, 그 리비전을 누가 언제 승인했는지 알 수 없다. 이 마일스톤으로 단계 커밋이 그것을 읽히는 값으로도 지닌다.

## 장면

| 누가 | 바라는 것 | 받는 것 |
| --- | --- | --- |
| 감사하는 사람 | Multica를 열지 않고, 커밋마다 어느 플랜이 누구의 승인으로 들어갔는지 | `git log`의 트레일러 |
| forge의 리뷰어 | 풀 리퀘스트의 커밋이 승인된 플랜 아래에서 만들어졌는지 | 커밋 메시지 끝의 트레일러 |
| Multica를 옮기거나 닫은 뒤의 팀 | 지난 승인의 기록 | 이슈 키, 리비전 번호, 승인한 사람과 때 |
| 트레일러를 의심하는 사람 | 손으로 쓴 트레일러인지 | 승인 활동의 id로 Multica의 타임라인과 대조한다 |

## 정한 것

- **트레일러 다섯을 더한다.**

  | 트레일러 | 값 | 붙는 커밋 |
  | --- | --- | --- |
  | `Steprail-Issue-Key` | 커밋할 때의 이슈 키 | 모든 단계 커밋 |
  | `Steprail-Plan-Revision-Number` | 기댄 플랜 리비전의 번호 | `Steprail-Plan-Revision`이 붙는 커밋 |
  | `Steprail-Approved-By` | 승인한 member, `이름 <user id>`. Multica가 이름을 주지 않으면 `<user id>` | 저장소 계약이 승인을 요구하는 커밋 |
  | `Steprail-Approved-At` | 승인한 때, UTC의 RFC 3339 | 위와 같다 |
  | `Steprail-Approval` | 승인한 타임라인 활동, 곧 backlog에서 옮긴 status 변경의 id | 위와 같다 |

  - 이슈, 플랜 리비전, 실행의 트레일러는 Multica의 객체 id를 담는다. `Steprail-Approval`도 승인이라는 Multica 객체의 id를 담아 이 규칙을
    따른다. 나머지 넷은 사람이 읽는 값이다.
  - 승인한 사람의 이름과 user id를 함께 남기는 것은 메인테이너가 골랐다. push한 기록은 지울 수 없으므로 이름이 git에 영구히 남는다.
- **트레일러는 승인의 사본이다.** 판정은 지금처럼 타임라인에서 한다. 단계 도구는 커밋하기 직전에 내린 그 판정의 결과를 적는다. 누구나 같은
  트레일러를 손으로 쓸 수 있으므로, 트레일러만으로 승인되었다고 믿지 않는다. Multica가 있는 동안은 `Steprail-Approval`의 활동을 타임라인에서
  찾아 대조한다.
- **트레일러는 단계 도구가 커밋 메시지의 마지막 문단으로 직접 쓴다.** `git commit --trailer`에 맡기면 두 가지가 끼어든다.
  - 저장소의 `trailer.*` 설정이 끼어든다. git은 한 키가 다른 키의 접두어이면 같은 키로 보므로, 예컨대 `trailer.ifexists=replace`에서는
    `Steprail-Issue`가 `Steprail-Issue-Key`에 덮인다.
  - 에이전트가 쓴 요약이 `Key: value` 줄로 끝나면 그 줄이 단계 도구의 트레일러와 한 묶음이 되어, 요약으로 승인 트레일러를 위조할 수
    있다.

  직접 쓴 마지막 문단만 git이 트레일러로 읽으므로, 요약의 그런 줄은 본문으로 남는다.
- **Steprail이 트레일러로 정하는 일은 바뀌지 않는다.** 단계 도구는 지금처럼 `Steprail-Issue`와 `Steprail-Plan-Revision`의 id로 커밋을 이슈와
  리비전에 잇는다. 키는 워크스페이스의 접두어가 바뀌면 달라질 수 있고, 번호와 이름은 사람이 읽으라고 남기는 값이다.

## 버린 것

| 길 | 버린 이유 |
| --- | --- |
| 플랜 본문이나 그 다이제스트를 트레일러에 남기기 | 본문은 Multica에 두기로 했다. 다이제스트는 대조할 본문이 git에 없으면 읽히지 않고, Multica가 있으면 리비전 댓글로 충분하다 |
| 승인한 사람의 user id만 남기기 | Multica 없이는 누군지 읽히지 않는다 |
| 트레일러로 승인을 판정하기 | 누구나 쓸 수 있다. 승인은 에이전트가 위조하지 못하는 status 변경으로 받는다 |
| 단계 도구가 트레일러를 타임라인과 대조하기 | 단계 도구가 만든 커밋은 이미 같은 판정을 거쳤다. 손으로 쓴 트레일러를 찾는 일은 `Steprail-Issue`를 위조한 커밋을 찾는 일과 같아, 감사하는 쪽이 활동 id로 한다 |

## 결정과 계약에서 바뀌는 것

- 공개 계약인 트레일러에 키 다섯이 더해진다. v0은 호환되지 않게 바뀔 수 있으므로 버전은 0 그대로다. 이슈 키는 모든 단계 커밋에 붙으므로
  필수이고, 나머지는 없을 수 있다. 하네스 도구가 커밋 메시지 검사에서 Steprail의 트레일러를 키로 받아들이고 있다면 새 키도 받아들여야 한다.
- 승인의 결정 기록과 진행 중인 작업의 결정 기록은 바뀌지 않는다. 승인의 근거는 그대로 타임라인이다.
- 용어집의 트레일러 행이 바뀐다.

## 판정 지표

- 승인을 요구하는 저장소의 단계 커밋 가운데 승인 트레일러를 지닌 비율. 단계 도구가 만든 커밋이면 모두 지녀야 한다.
- 감사나 리뷰에서 커밋의 승인을 물었을 때 Multica를 열지 않고 답한 수.

## 확인한 것

팀이 운영하는 dev 배포에서 Codex 로컬 세션이 만든 단계 커밋에 이슈 키와 플랜 리비전 번호의 트레일러가 붙었다(premises.md의
[로컬 세션](../premises.md#로컬-세션)). 그 저장소는 승인을 선언하지 않았으므로, 승인의 트레일러는 시험으로만 확인했다. forge의 커밋 화면은 메인테이너가 시험 저장소에
push해 보지 않기로 해서 보지 않았다. 트레일러는 메시지의 마지막 문단이므로 forge는 그것을 본문의 일부로 보일 것으로 본다.
