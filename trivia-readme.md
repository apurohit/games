# Trivia

The admin can create a **Trivia** game from the **Games** panel. Trivia games use the same per-game password and lobby flow as bingo, then show the configured categories and difficulties instead of prize categories.

Before starting, choose the categories, difficulties (`easy`, `medium`, `hard`), question count (1-50), whether questions are timed, and the timer length (3-120 seconds); **Select all** and **Deselect all** toggle every category, and each category shows how many matching questions remain on the current trivia day. Timed questions are off by default; the timer only auto-reveals the answer, while response elapsed time is recorded and shown in the results either way, to a tenth of a second (for example `2.3s`). Each player answers each question once; the admin reveals the answer and advances. Scores are the count of correct answers, and each question also records the fastest correct answer. The game finishes after the last question and is archived under **Past games** with its scores and the quickest correct answer for each question.

By default the app uses the bundled question bank in `public/trivia-questions.json`. To use custom questions, write `<DATA_DIR>/trivia.json` with the same shape:

```json
{
  "questions": [
    {
      "id": "sci-1",
      "category": "Science",
      "difficulty": "easy",
      "prompt": "Which planet is closest to the Sun?",
      "choices": ["Venus", "Mercury", "Mars", "Earth"],
      "answer": 1
    }
  ]
}
```

`id` must be unique, `category` and `prompt` non-empty, and `choices` must contain either four non-empty strings (multiple choice) or two non-empty strings (true/false); `answer` is a zero-based index below the number of choices. `difficulty` is optional and defaults to `medium` when omitted. True/false questions use the same answer flow: the player picks one of the two choices, and the UI renders them in file order without A/B badges.

On first start the app converts the question bank into a SQLite database at `<DATA_DIR>/trivia.db` and uses that database for category, difficulty and question queries. While `trivia.db` exists it is opened read-only and `trivia.json` is ignored, so later edits to `trivia.json` have no effect until the database is rebuilt. The **Admin → Trivia maintenance → Rebuild SQLite DB** button recreates `trivia.db` from the JSON seed and switches the running server to the new question bank without a restart; deleting `trivia.db` and restarting still works. A rebuild requires `<DATA_DIR>/trivia.json` while `trivia.db` exists: without the file the request is refused, so a custom bank that exists only as `trivia.db` is never replaced by the bundled seed. A rebuild also reconciles the saved setup of trivia games that have not started: categories missing from the new bank are dropped, difficulties widen when the selection matches nothing, and the question count is clamped to what the new bank can supply. A database that exists but cannot be read or validated aborts startup with its path; a missing one is recreated from the seed. The database can be queried directly, for example:

```sh
sqlite3 data/trivia.db 'select category, count(*) from questions group by 1 order by 1'
```

If `<DATA_DIR>/trivia.json` exists but cannot be read or parsed and no database exists, startup fails with the file path instead of silently falling back to the bundled bank. `public/trivia-questions-samples.json` is a 20-question example bank you can copy to `<DATA_DIR>/trivia.json` as a starting point.

Questions already asked on the same trivia day are skipped until the fresh pool is exhausted, so consecutive games do not repeat questions. The day boundary is UTC by default; set `TRIVIA_DAY_OFFSET_MINUTES` (see **Configuration** in the [main README](README.md#configuration)) to align it with local midnight. The **Admin → Trivia maintenance → Clear question cache** button forgets those recorded ids, so the next game may ask questions that were already used.
