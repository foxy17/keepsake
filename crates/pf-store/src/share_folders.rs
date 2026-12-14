use crate::{DbResultExt, Store, cleanup::SHARED};
use pf_core::api::{ShareFolder, ShareFolderChange};
use pf_core::types::{EventId, PhotoId};
use pf_core::{Error, Result};
use rusqlite::{OptionalExtension, params};

impl Store {
    pub fn share_folders(&self, event: EventId) -> Result<Vec<ShareFolder>> {
        let conn = self.conn();
        folders(&conn, event)
    }

    pub fn folder_by_token(&self, token: &str) -> Result<Option<(i64, EventId, String)>> {
        self.conn()
            .query_row(
                "SELECT id,event_id,name FROM share_folders WHERE token=?1",
                [token],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .db()
    }

    pub fn edit_share_folder(
        &self,
        event: EventId,
        change: ShareFolderChange,
        token: &str,
    ) -> Result<Vec<ShareFolder>> {
        use ShareFolderChange::*;
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let folder = match &change {
            Create { name, .. } => {
                tx.execute(
                    "INSERT INTO share_folders(event_id,name,token) VALUES (?1,?2,?3)",
                    params![event, name, token],
                )
                .db()?;
                tx.last_insert_rowid()
            }
            Add { id, .. } | Remove { id, .. } | Rename { id, .. } | Revoke { id } => tx
                .query_row(
                    "SELECT id FROM share_folders WHERE id=?1 AND event_id=?2",
                    params![id, event],
                    |r| r.get(0),
                )
                .optional()
                .db()?
                .ok_or(Error::NotFound)?,
        };
        match change {
            Create { ids, .. } | Add { ids, .. } => {
                let mut add = tx
                    .prepare(&format!(
                        "INSERT OR REPLACE INTO share_folder_photos(folder_id,photo_id)
                    SELECT ?1,id FROM photos WHERE event_id=?2 AND id=?3 AND {SHARED}"
                    ))
                    .db()?;
                for id in ids {
                    if add.execute(params![folder, event, id]).db()? == 0 {
                        return Err(Error::Invalid("photo_not_shared".into()));
                    }
                }
            }
            Remove { ids, .. } => {
                let mut remove = tx
                    .prepare("DELETE FROM share_folder_photos WHERE folder_id=?1 AND photo_id=?2")
                    .db()?;
                for id in ids {
                    remove.execute(params![folder, id]).db()?;
                }
            }
            Rename { name, .. } => {
                tx.execute(
                    "UPDATE share_folders SET name=?1 WHERE id=?2",
                    params![name, folder],
                )
                .db()?;
            }
            Revoke { .. } => {
                tx.execute("DELETE FROM share_folders WHERE id=?1", [folder])
                    .db()?;
            }
        }
        tx.execute(
            "UPDATE events SET exclusion_rev=exclusion_rev+1 WHERE id=?1",
            [event],
        )
        .db()?;
        let result = folders(&tx, event)?;
        tx.commit().db()?;
        Ok(result)
    }

    pub fn folder_photo_ids(&self, event: EventId, folder: i64) -> Result<Vec<PhotoId>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT id FROM photos WHERE event_id=?1 AND id IN
            (SELECT photo_id FROM share_folder_photos WHERE folder_id=?2)
            AND {SHARED} ORDER BY rel_path"
            ))
            .db()?;
        stmt.query_map(params![event, folder], |r| r.get(0))
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }
}

fn folders(conn: &rusqlite::Connection, event: EventId) -> Result<Vec<ShareFolder>> {
    let mut stmt = conn
        .prepare("SELECT id,name,token FROM share_folders WHERE event_id=?1 ORDER BY id DESC")
        .db()?;
    let mut members = conn
        .prepare("SELECT photo_id FROM share_folder_photos WHERE folder_id=?1 ORDER BY photo_id")
        .db()?;
    let rows = stmt
        .query_map([event], |r| {
            let id = r.get(0)?;
            Ok(ShareFolder {
                id,
                name: r.get(1)?,
                path: format!("/s/{}/", r.get::<_, String>(2)?),
                ids: members
                    .query_map([id], |p| p.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
            })
        })
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}
