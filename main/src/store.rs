use crate::{Calibration, Error};
use sqlx::{sqlite::SqliteConnectOptions, Connection, Row, SqliteConnection};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) async fn connect(url: &str, debug: bool) -> Result<SqliteConnection, Error> {
    let mut db = if !url.is_empty() {
        SqliteConnection::connect(url).await?
    } else if debug {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir = manifest.with_file_name("data");
        std::fs::create_dir_all(&dir)?;
        SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(dir.join("dev.sqlite"))
                .create_if_missing(true),
        )
        .await?
    } else {
        return Err("DATABASE_URL is required when DEBUG is disabled".into());
    };
    sqlx::migrate!().run(&mut db).await?;
    Ok(db)
}

pub(crate) async fn latest(db: &mut SqliteConnection) -> Result<Option<Calibration>, sqlx::Error> {
    let row = sqlx::query("SELECT * FROM calibrations ORDER BY version DESC LIMIT 1")
        .fetch_optional(db)
        .await?;
    row.map(|row| {
        let values = |prefix: &str| {
            let mut values = [None; 4];
            for (slot, channel) in values.iter_mut().zip(["fl", "fr", "rl", "rr"]) {
                *slot = row.try_get(format!("{prefix}_{channel}").as_str())?;
            }
            Ok::<_, sqlx::Error>(values)
        };
        Ok(Calibration {
            version: row.try_get("version")?,
            created_at_ms: row.try_get("created_at_ms")?,
            offset: values("offset")?,
            scale: values("scale")?,
            weight_kg: values("weight_kg")?,
            step: row.try_get("step")?,
        })
    })
    .transpose()
}

pub(crate) async fn append(db: &mut SqliteConnection, next: &mut Calibration) -> Result<(), Error> {
    next.created_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?;
    let mut insert = sqlx::query(
        "INSERT INTO calibrations (
            version, created_at_ms, step, offset_fl, offset_fr, offset_rl, offset_rr,
            scale_fl, scale_fr, scale_rl, scale_rr, weight_kg_fl, weight_kg_fr, weight_kg_rl, weight_kg_rr
        ) VALUES ((SELECT COALESCE(MAX(version), 0) + 1 FROM calibrations),
            $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
        RETURNING version",
    ).bind(next.created_at_ms).bind(&next.step);
    for value in next
        .offset
        .into_iter()
        .chain(next.scale)
        .chain(next.weight_kg)
    {
        insert = insert.bind(value);
    }
    let rows = insert.fetch_all(db).await?;
    let row = rows.first().ok_or(sqlx::Error::RowNotFound)?;
    next.version = row.try_get("version")?;
    Ok(())
}
