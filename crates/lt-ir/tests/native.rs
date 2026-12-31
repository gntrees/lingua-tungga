use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};
use lt_ir::{
    lower_program, native_binding_impl_name, native_fn_impl_name, native_module_slug, IrExpr,
    IrStmt,
};

fn lower(files: &[(&str, &str)], entry: &str) -> lt_ir::IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "type errors: {:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "lowering errors: {diagnostics:#?}");
    ir
}

#[test]
fn lowers_native_metadata_and_dummy_impl_bodies() {
    let source = r#"fs :: native {
  File :: struct {
    fd: I64
  }

  MAX_PATH: I64

  read :: (file: File, path: Utf8) -> Utf8
  close :: (file: File)

  expose { File, MAX_PATH, close, read }
}
"#;
    let ir = lower(&[("fs.lt", source)], "fs.lt");
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "fs")
        .expect("fs module");
    assert!(module.is_native);

    let read = module
        .functions
        .iter()
        .find(|function| function.name == "read")
        .expect("read");
    assert!(read.is_native);
    assert!(read.is_receiver);
    assert_eq!(read.params.len(), 2);
    match &read.body.stmts[0] {
        IrStmt::Return(Some(IrExpr::FnCall {
            impl_name, args, ..
        })) => {
            assert_eq!(impl_name.as_deref(), Some("__lt_native_fs_read"));
            assert_eq!(args.len(), 2);
        }
        other => panic!("expected native impl call, found {other:?}"),
    }
    assert_eq!(read.params[1].name, "path");

    let close = module
        .functions
        .iter()
        .find(|function| function.name == "close")
        .expect("close");
    assert!(close.is_native);
    match &close.body.stmts[0] {
        IrStmt::Expr(IrExpr::FnCall { impl_name, .. }) => {
            assert_eq!(impl_name.as_deref(), Some("__lt_native_fs_close"))
        }
        other => panic!("expected unit native impl call, found {other:?}"),
    }

    let max = module
        .bindings
        .iter()
        .find(|binding| binding.name == "MAX_PATH")
        .expect("MAX_PATH");
    assert!(max.is_native);
    assert!(matches!(
        &max.value,
        IrExpr::FnCall { impl_name: Some(name), args, .. }
            if name == "__lt_native_get_fs_MAX_PATH" && args.is_empty()
    ));
}

#[test]
fn normal_packages_are_not_marked_native() {
    let source = r#"plain :: package {
  N: I64 :: 2
  twice :: (x: I64) -> I64 {
    x
  }

  expose { N, twice }
}
"#;
    let ir = lower(&[("plain.lt", source)], "plain.lt");
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "plain")
        .expect("plain module");
    assert!(!module.is_native);
    assert!(module.functions.iter().all(|function| !function.is_native));
    assert!(module.bindings.iter().all(|binding| !binding.is_native));
}

#[test]
fn native_impl_symbol_names_are_deterministic_and_unique() {
    assert_eq!(native_module_slug("fs"), "fs");
    assert_eq!(native_module_slug("fs/io"), "fs_2Fio");
    assert_eq!(native_module_slug("fs_io"), "fs_5Fio");
    assert_ne!(native_module_slug("fs/io"), native_module_slug("fs_io"));
    assert_eq!(native_module_slug("_deps/acme/fs"), "_5Fdeps_2Facme_2Ffs");

    assert_eq!(native_fn_impl_name("fs", "read"), "__lt_native_fs_read");
    assert_eq!(
        native_fn_impl_name("fs/io", "read"),
        "__lt_native_fs_2Fio_read"
    );
    assert_eq!(
        native_binding_impl_name("fs", "MAX_PATH"),
        "__lt_native_get_fs_MAX_PATH"
    );
    assert_eq!(
        native_binding_impl_name("net", "MAX_PATH"),
        "__lt_native_get_net_MAX_PATH"
    );
    assert_ne!(
        native_binding_impl_name("fs", "MAX_PATH"),
        native_binding_impl_name("net", "MAX_PATH")
    );

    let source = r#"fs :: native {
  MAX_PATH: I64
  read :: (path: Utf8) -> Utf8

  expose { MAX_PATH, read }
}
"#;
    let ir = lower(&[("fs.lt", source)], "fs.lt");
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "fs")
        .expect("fs module");
    assert_eq!(module.native_fn_impl_name("read"), "__lt_native_fs_read");
    assert_eq!(
        module.native_binding_impl_name("MAX_PATH"),
        "__lt_native_get_fs_MAX_PATH"
    );
}
