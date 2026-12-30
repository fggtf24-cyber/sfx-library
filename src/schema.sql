PRAGMA journal_mode=WAL;
    CREATE TABLE IF NOT EXISTS libraries(id INTEGER PRIMARY KEY, path TEXT UNIQUE, name TEXT);
    CREATE TABLE IF NOT EXISTS sounds(
      id INTEGER PRIMARY KEY, lib_id INTEGER, path TEXT UNIQUE, name TEXT, ext TEXT,
      duration REAL, sr INTEGER, bits INTEGER, ch INTEGER,
      description TEXT DEFAULT '', category TEXT DEFAULT '', keywords TEXT DEFAULT '',
      fav INTEGER DEFAULT 0, uses INTEGER DEFAULT 0, plays INTEGER DEFAULT 0, last_used REAL, mtime REAL, size INTEGER);
    CREATE INDEX IF NOT EXISTS sounds_lib ON sounds(lib_id);
    CREATE VIRTUAL TABLE IF NOT EXISTS sounds_fts USING fts5(name, description, category, keywords, content='sounds', content_rowid='id', tokenize='unicode61');
    CREATE TRIGGER IF NOT EXISTS s_ai AFTER INSERT ON sounds BEGIN
      INSERT INTO sounds_fts(rowid,name,description,category,keywords) VALUES(new.id,new.name,new.description,new.category,new.keywords); END;
    CREATE TRIGGER IF NOT EXISTS s_ad AFTER DELETE ON sounds BEGIN
      INSERT INTO sounds_fts(sounds_fts,rowid,name,description,category,keywords) VALUES('delete',old.id,old.name,old.description,old.category,old.keywords); END;

  CREATE TABLE IF NOT EXISTS marks(path TEXT PRIMARY KEY, fav INTEGER, uses INTEGER, plays INTEGER, last_used REAL);
  CREATE TRIGGER IF NOT EXISTS s_keep BEFORE DELETE ON sounds WHEN old.fav OR old.uses OR old.plays BEGIN
    INSERT OR REPLACE INTO marks VALUES(old.path, old.fav, old.uses, old.plays, old.last_used); END;
  CREATE TRIGGER IF NOT EXISTS s_back AFTER INSERT ON sounds WHEN EXISTS(SELECT 1 FROM marks WHERE path=new.path) BEGIN
    UPDATE sounds SET (fav, uses, plays, last_used) = (SELECT fav, uses, plays, last_used FROM marks WHERE path=new.path) WHERE id=new.id;
    DELETE FROM marks WHERE path=new.path; END;
DROP TRIGGER IF EXISTS s_au;
    CREATE TRIGGER s_au AFTER UPDATE OF name, description, category, keywords ON sounds BEGIN
      INSERT INTO sounds_fts(sounds_fts,rowid,name,description,category,keywords) VALUES('delete',old.id,old.name,old.description,old.category,old.keywords);
      INSERT INTO sounds_fts(rowid,name,description,category,keywords) VALUES(new.id,new.name,new.description,new.category,new.keywords); END;
