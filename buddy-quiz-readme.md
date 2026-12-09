# Buddy Quiz

The admin can create a **Buddy Quiz** game from the **Games** panel. Players join with the game password, then each picks a buddy from the logged-in players. A pair exists only when both players pick each other; everyone else sits out. Pairing locks when the game starts.

Before starting, choose the question count per pair (1-50) and any question tags to include. The admin then picks the next pair at random; the two players answer one question at a time, and the admin grades each answer as **Wrong** (0 points), **Partial** (½ point) or **Correct** (1 point). A player always sees their own answer, but the partner's answer stays hidden until the admin has graded both of them; the admin console and the finished-game results show every answer. A pair's joint score is the sum of both players' points. Each pair gets a fresh random draw, so different pairs may see some of the same questions. The game finishes when every pair has played and is archived under **Past games**. Results show two ranked, highest-first lists — **Buddy scores** (each pair's joint points) and **Individual scores** (each player's own points) — on the player screen, the admin console and **Past games**; the archive keeps every answer and grade. Once the game is finished, every pair and every player tied at the top with a non-zero score is marked **Winner**, so ties produce co-winners.

By default the app uses the bundled bank in `public/buddy-questions.json`. To use custom questions, write `<DATA_DIR>/buddy.json` with the same shape:

```json
{
  "questions": [
    { "id": "bq-1", "prompt": "What is your buddy's favorite color?", "choices": ["Red", "Blue", "Green", "Yellow"] },
    { "id": "bq-2", "tag": "couple", "prompt": "Where did you and your buddy go on your first date?" }
  ]
}
```

`id` and `prompt` must be non-empty and ids unique. `tag` is optional and trimmed. `choices` may be omitted or empty for a free-text answer, otherwise it must contain exactly two or four non-empty strings for a single-selection answer. Untagged questions are generic and always eligible; tagged questions are only drawn once the admin selects their tag. The bank is read at startup, so restart the server after editing `<DATA_DIR>/buddy.json`. There is no timer: questions stay open until the admin grades both players and advances.
