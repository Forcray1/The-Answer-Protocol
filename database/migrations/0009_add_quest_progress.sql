-- Quests in progress (stage and counter), as a JSON list.
ALTER TABLE players ADD COLUMN quest_progress TEXT NOT NULL DEFAULT '[]';
