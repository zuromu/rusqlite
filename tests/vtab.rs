//! Ensure Virtual tables can be declared outside `rusqlite` crate.
#[cfg(all(feature = "vtab", target_family = "wasm", target_os = "unknown"))]
use wasm_bindgen_test::wasm_bindgen_test as test;

#[cfg(feature = "vtab")]
#[test]
fn test_dummy_module() -> rusqlite::Result<()> {
    use rusqlite::vtab::{
        Context, Filters, IndexInfo, Module, VTab, VTabConnection, VTabCursor, sqlite3_vtab,
        sqlite3_vtab_cursor,
    };
    use rusqlite::{Connection, Result, version_number};
    use std::borrow::Cow;
    use std::ffi::CStr;
    use std::marker::PhantomData;
    use std::os::raw::c_int;

    const MODULE: Module<DummyTab> = Module::eponymous_only_module();

    #[repr(C)]
    struct DummyTab {
        /// Base class. Must be first
        base: sqlite3_vtab,
    }
    unsafe impl Send for DummyTab {}

    unsafe impl<'vtab> VTab<'vtab> for DummyTab {
        type Aux = ();
        type Cursor = DummyTabCursor<'vtab>;

        fn connect(
            _: &mut VTabConnection,
            aux: Option<&()>,
            _module_name: &[u8],
            _database_name: &[u8],
            _table_name: &[u8],
            _args: &[&[u8]],
        ) -> Result<(Cow<'static, CStr>, Self)> {
            debug_assert_eq!(aux, None);
            let vtab = Self {
                base: sqlite3_vtab::default(),
            };
            Ok((Cow::Borrowed(c"CREATE TABLE x(value)"), vtab))
        }

        fn best_index(&self, info: &mut IndexInfo) -> Result<bool> {
            info.set_estimated_cost(1.);
            Ok(true)
        }

        fn open(&mut self) -> Result<DummyTabCursor<'vtab>> {
            Ok(DummyTabCursor::default())
        }
    }

    #[derive(Default)]
    #[repr(C)]
    struct DummyTabCursor<'vtab> {
        /// Base class. Must be first
        base: sqlite3_vtab_cursor,
        /// The rowid
        row_id: i64,
        phantom: PhantomData<&'vtab DummyTab>,
    }

    unsafe impl VTabCursor for DummyTabCursor<'_> {
        fn filter(
            &mut self,
            _idx_num: c_int,
            _idx_str: Option<&CStr>,
            _args: &Filters<'_>,
        ) -> Result<()> {
            self.row_id = 1;
            Ok(())
        }

        fn next(&mut self) -> Result<()> {
            self.row_id += 1;
            Ok(())
        }

        fn eof(&self) -> bool {
            self.row_id > 1
        }

        fn column(&self, ctx: &mut Context, _: c_int) -> Result<()> {
            ctx.set_result(self.row_id)
        }

        fn rowid(&self) -> Result<i64> {
            Ok(self.row_id)
        }
    }

    let db = Connection::open_in_memory()?;

    db.create_module::<DummyTab, _>(c"dummy", &MODULE, None)?;

    let version = version_number();
    if version < 3_009_000 {
        return Ok(());
    }

    let mut s = db.prepare("SELECT * FROM dummy()")?;

    let dummy = s.query_row([], |row| row.get::<_, i32>(0))?;
    assert_eq!(1, dummy);
    Ok(())
}

#[cfg(feature = "vtab")]
#[test]
fn test_vtab_open_and_drop_table() -> rusqlite::Result<()> {
    use rusqlite::vtab::{
        Context, CreateVTab, Filters, IndexInfo, Module, VTab, VTabConnection, VTabCursor,
        VTabKind, sqlite3_vtab, sqlite3_vtab_cursor,
    };
    use rusqlite::{Connection, Result};
    use std::borrow::Cow;
    use std::ffi::CStr;
    use std::os::raw::c_int;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    const MODULE: Module<OwnedTab> = Module::read_only_module();

    #[repr(C)]
    struct OwnedTab {
        base: sqlite3_vtab,
        label: Arc<String>,
        dropped: Arc<AtomicBool>,
    }
    unsafe impl Send for OwnedTab {}

    impl Drop for OwnedTab {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    unsafe impl<'vtab> VTab<'vtab> for OwnedTab {
        type Aux = Arc<AtomicBool>;
        type Cursor = OwnedTabCursor;

        fn connect(
            _: &mut VTabConnection,
            aux: Option<&Self::Aux>,
            _module_name: &[u8],
            _database_name: &[u8],
            _table_name: &[u8],
            _args: &[&[u8]],
        ) -> Result<(Cow<'static, CStr>, Self)> {
            let vtab = Self {
                base: sqlite3_vtab::default(),
                label: Arc::new(String::from("before-drop")),
                dropped: Arc::clone(aux.expect("aux dropped flag")),
            };
            Ok((Cow::Borrowed(c"CREATE TABLE x(value TEXT)"), vtab))
        }

        fn best_index(&self, info: &mut IndexInfo) -> Result<bool> {
            info.set_estimated_cost(1.);
            Ok(true)
        }

        fn open(&mut self) -> Result<Self::Cursor> {
            Ok(OwnedTabCursor {
                base: sqlite3_vtab_cursor::default(),
                row_id: 0,
                label: Arc::clone(&self.label),
            })
        }
    }

    impl CreateVTab<'_> for OwnedTab {
        const KIND: VTabKind = VTabKind::Default;
    }

    #[repr(C)]
    struct OwnedTabCursor {
        base: sqlite3_vtab_cursor,
        row_id: i64,
        label: Arc<String>,
    }

    unsafe impl VTabCursor for OwnedTabCursor {
        fn filter(
            &mut self,
            _idx_num: c_int,
            _idx_str: Option<&CStr>,
            _args: &Filters<'_>,
        ) -> Result<()> {
            self.row_id = 1;
            Ok(())
        }

        fn next(&mut self) -> Result<()> {
            self.row_id += 1;
            Ok(())
        }

        fn eof(&self) -> bool {
            self.row_id > 1
        }

        fn column(&self, ctx: &mut Context, _: c_int) -> Result<()> {
            ctx.set_result(&*self.label)
        }

        fn rowid(&self) -> Result<i64> {
            Ok(self.row_id)
        }
    }

    let db = Connection::open_in_memory()?;
    let dropped = Arc::new(AtomicBool::new(false));
    db.create_module::<OwnedTab, _>(c"owned_tab", &MODULE, Some(Arc::clone(&dropped)))?;
    db.execute_batch("CREATE VIRTUAL TABLE t USING owned_tab")?;

    let val: String = db.query_row("SELECT value FROM t", [], |row| row.get(0))?;
    assert_eq!(val, "before-drop");
    assert!(!dropped.load(Ordering::SeqCst));

    db.execute_batch("DROP TABLE t")?;
    assert!(dropped.load(Ordering::SeqCst));
    assert!(
        db.query_row("SELECT value FROM t", [], |row| row.get::<_, String>(0))
            .is_err()
    );
    Ok(())
}
