//! Routes: what matches, what wins, and which tables are refused when they are built.
use crate::request::Method;
use crate::route::{Found, RouteError, Routes, MAX_ROUTES};

fn table(patterns: &[&'static str]) -> Routes<&'static str> {
    Routes::build(patterns.iter().map(|p| (*p, *p)).collect()).unwrap()
}

fn refused(patterns: &[&'static str]) -> RouteError {
    let error = Routes::build(patterns.iter().map(|p| (*p, ())).collect()).unwrap_err();
    assert!(!error.to_string().is_empty() && !error.to_string().contains('\n'));
    error
}

/// The pattern that wins and its parameters as `name=value`, or the status.
fn find(routes: &Routes<&'static str>, method: Method, path: &str) -> Result<(&'static str, Vec<String>), u16> {
    match routes.find(method, path) {
        Found::Match { value, params } => Ok((*value, params.iter().map(|(n, v)| format!("{n}={v}")).collect())),
        Found::NotFound => Err(404),
        Found::WrongMethod { .. } => Err(405),
    }
}

#[test]
fn literals_and_parameters() {
    let routes = table(&["GET /", "GET /users", "GET /users/{id}", "POST /users", "GET /users/{id}/posts/{post}"]);
    assert_eq!(find(&routes, Method::Get, "/"), Ok(("GET /", vec![])));
    assert_eq!(find(&routes, Method::Get, "/users"), Ok(("GET /users", vec![])));
    assert_eq!(find(&routes, Method::Get, "/users/42"), Ok(("GET /users/{id}", vec!["id=42".to_string()])));
    assert_eq!(find(&routes, Method::Post, "/users"), Ok(("POST /users", vec![])));
    let deep = find(&routes, Method::Get, "/users/a b/posts/ñ").unwrap();
    assert_eq!(deep, ("GET /users/{id}/posts/{post}", vec!["id=a b".to_string(), "post=ñ".to_string()]));
    assert_eq!(routes.len(), 5);
    assert!(!routes.is_empty());
}

#[test]
fn what_does_not_match_is_404() {
    let routes = table(&["GET /users/{id}", "GET /a"]);
    for path in ["/", "/users", "/users/", "/users/1/", "/users/1/2", "/A", "/a/", "//a", "", "users/1", "*"] {
        assert_eq!(find(&routes, Method::Get, path), Err(404), "{path:?}");
    }
    assert_eq!(find(&Routes::build(vec![]).unwrap(), Method::Get, "/"), Err(404));
}

#[test]
fn the_rest_of_a_path() {
    let routes = table(&["GET /files/{rest...}", "GET /files/readme", "GET /{all...}"]);
    assert_eq!(find(&routes, Method::Get, "/files/a/b/c.txt"), Ok(("GET /files/{rest...}", vec!["rest=a/b/c.txt".to_string()])));
    assert_eq!(find(&routes, Method::Get, "/files/a/"), Ok(("GET /files/{rest...}", vec!["rest=a/".to_string()])));
    assert_eq!(find(&routes, Method::Get, "/files/readme"), Ok(("GET /files/readme", vec![])));
    // The rest is never empty
    assert_eq!(find(&routes, Method::Get, "/files/"), Ok(("GET /{all...}", vec!["all=files/".to_string()])));
    assert_eq!(find(&routes, Method::Get, "/files"), Ok(("GET /{all...}", vec!["all=files".to_string()])));
    assert_eq!(find(&routes, Method::Get, "/"), Err(404));
}

/// At the first place where two patterns differ, a word wins over a parameter, and a parameter over a rest.
#[test]
fn the_more_exact_pattern_wins() {
    let routes = table(&["GET /{a}/{b}", "GET /users/{id}", "GET /{a}/me", "GET /users/me", "GET /{rest...}"]);
    assert_eq!(find(&routes, Method::Get, "/users/me").unwrap().0, "GET /users/me");
    assert_eq!(find(&routes, Method::Get, "/users/7").unwrap().0, "GET /users/{id}");
    assert_eq!(find(&routes, Method::Get, "/teams/me").unwrap().0, "GET /{a}/me");
    assert_eq!(find(&routes, Method::Get, "/teams/7").unwrap().0, "GET /{a}/{b}");
    assert_eq!(find(&routes, Method::Get, "/teams/7/x").unwrap().0, "GET /{rest...}");
    // The order in the table does not count
    let turned = table(&["GET /{rest...}", "GET /users/me", "GET /{a}/me", "GET /users/{id}", "GET /{a}/{b}"]);
    assert_eq!(find(&turned, Method::Get, "/users/me").unwrap().0, "GET /users/me");
    assert_eq!(find(&turned, Method::Get, "/users/7").unwrap().0, "GET /users/{id}");
    // The first difference decides, also when a later one points the other way
    let crossed = table(&["GET /a/{x}/c", "GET /{y}/b/c"]);
    assert_eq!(find(&crossed, Method::Get, "/a/b/c").unwrap().0, "GET /a/{x}/c");
}

/// RFC 9110, 15.5.6: 405 names the methods that the path has.
#[test]
fn another_method_is_405_with_allow() {
    let routes = table(&["GET /users/{id}", "DELETE /users/{id}", "POST /users", "PUT /users/me"]);
    let allow = |method: Method, path: &str| match routes.find(method, path) {
        Found::WrongMethod { allow } => allow,
        other => panic!("{other:?}"),
    };
    assert_eq!(allow(Method::Post, "/users/7"), "GET, HEAD, DELETE");
    assert_eq!(allow(Method::Get, "/users"), "POST");
    assert_eq!(allow(Method::Patch, "/users/me"), "GET, HEAD, PUT, DELETE");
    assert_eq!(find(&routes, Method::Post, "/nothing"), Err(404));
    let answer = routes.find(Method::Post, "/users/7").response().unwrap();
    assert_eq!((answer.status, answer.header("allow")), (405, Some("GET, HEAD, DELETE")));
    assert_eq!(routes.find(Method::Post, "/nothing").response().unwrap().status, 404);
    assert!(routes.find(Method::Get, "/users/7").response().is_none());
}

/// RFC 9110, 9.3.2: HEAD is GET without the body, unless the table has its own.
#[test]
fn head_goes_to_get() {
    let routes = table(&["GET /a", "HEAD /b", "GET /b", "POST /c"]);
    assert_eq!(find(&routes, Method::Head, "/a").unwrap().0, "GET /a");
    assert_eq!(find(&routes, Method::Head, "/b").unwrap().0, "HEAD /b");
    assert_eq!(find(&routes, Method::Head, "/c"), Err(405));
}

#[test]
fn patterns_that_are_refused() {
    use RouteError::*;
    assert!(matches!(refused(&["/users"]), Shape(0, _)));
    assert!(matches!(refused(&["GET"]), Shape(0, _)));
    assert!(matches!(refused(&["GET users"]), Shape(0, _)));
    assert!(matches!(refused(&["GET  /users"]), Shape(0, _)));
    assert!(matches!(refused(&["GET /a", "get /users"]), Method(1, _)));
    assert!(matches!(refused(&["FETCH /users"]), Method(0, _)));
    for pattern in ["GET /a/{}", "GET /a/{id", "GET /a/id}", "GET /a/x{id}", "GET /a/{id}x", "GET /a/{i{d}}", "GET /a/{...}", "GET /{a-b}"]
    {
        assert!(matches!(refused(&[pattern]), Parameter(0, _)), "{pattern}");
    }
    assert!(matches!(refused(&["GET /{id}/x/{id}"]), Parameter(0, _)));
    assert!(matches!(refused(&["GET /{rest...}/x"]), Parameter(0, _)));
    // These could never match, because of how a path is read
    // The query is not a part of the path
    assert!(matches!(refused(&["GET /a?x=1"]), Shape(0, _)));
    assert!(matches!(refused(&["GET /a#b"]), Shape(0, _)));
    assert!(matches!(refused(&["GET /{a b}"]), Shape(0, _)));
    for pattern in ["GET /a/../b", "GET /a/./b", "GET /a\0", "GET /..", "GET /a/..\\b"] {
        assert!(matches!(refused(&[pattern]), Never(0, _)), "{pattern}");
    }
}

#[test]
fn patterns_that_overlap_are_refused() {
    use RouteError::*;
    assert_eq!(refused(&["GET /a", "POST /a", "GET /a"]), Same(0, 2));
    assert_eq!(refused(&["GET /users/{id}", "GET /users/{name}"]), Same(0, 1));
    assert_eq!(refused(&["GET /f/{rest...}", "GET /x", "GET /f/{other...}"]), Same(0, 2));
    // Different methods, or different in a word, are not the same
    table(&["GET /a", "POST /a", "GET /a/", "GET /A", "GET /{a}", "GET /{a}/"]);
    let many: Vec<(String, ())> = (0..=MAX_ROUTES).map(|i| (format!("GET /r{i}"), ())).collect();
    let borrowed = |n: usize| many[..n].iter().map(|(p, v)| (p.as_str(), *v)).collect::<Vec<_>>();
    assert_eq!(Routes::build(borrowed(MAX_ROUTES)).unwrap().len(), MAX_ROUTES);
    assert_eq!(Routes::build(borrowed(MAX_ROUTES + 1)).unwrap_err(), TooMany);
}
