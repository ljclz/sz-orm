//! 组1 补测批（N2 受控窗 2026-12-31）：sz-orm-search extensions/types 行为级缺口补测
//!
//! 盘点基线：现有 tests/integration.rs（memory/stub/builder）+ tests/error_test.rs（错误面）
//! + 内联单测（extensions.rs 37 / types.rs 8 / stub.rs 5 / memory.rs 9 / search.rs 2）。
//!
//! 本文件覆盖既有测试未触及的行为路径：
//!
//! - compute_facet 的 Number/Bool 值聚合、缺字段、size=0 边界
//! - faceted_search 未知索引错误路径
//! - BoostScorer 字段权重生效（非默认权重）
//! - to_meili_params 过滤器拼接（字符串与非字符串混合）
//! - to_es_dsl 排序 + 分页形状
//! - get_all_docs 未知索引错误路径
//! - 分词器组合行为（lowercase 关闭 + min_length 协同 / keyword 不切分 / 词频含停用词过滤）

use serde_json::json;
use sz_orm_search::{
    BoostScorer, FacetField, FacetedSearchExt, FieldBoost, MemoryFacetedSearch, MemorySearch,
    SearchError, SearchExt, SearchQuery, SortOrder, Tokenizer, TokenizerConfig, TokenizerType,
};

// --- compute_facet 值类型聚合（经 MemoryFacetedSearch::faceted_search 行为级驱动）---

#[tokio::test]
async fn facet_aggregates_numeric_and_bool_values() {
    let fs = MemoryFacetedSearch::from_new();
    fs.create_index("docs", &json!({})).await.unwrap();
    fs.index_doc("docs", "1", &json!({"year": 2026, "active": true}))
        .await
        .unwrap();
    fs.index_doc("docs", "2", &json!({"year": 2026, "active": false}))
        .await
        .unwrap();
    fs.index_doc("docs", "3", &json!({"year": 2025, "active": true}))
        .await
        .unwrap();

    let query = SearchQuery::match_all();
    let facets = vec![FacetField::new("year"), FacetField::new("active")];
    let result = fs.faceted_search("docs", &query, &facets).await.unwrap();

    assert_eq!(result.facets.len(), 2);
    // Number 值经 to_string 聚合：2026→2，2025→1
    let year = &result.facets[0];
    assert_eq!(year.field, "year");
    assert_eq!(year.values.len(), 2);
    let y2026 = year.values.iter().find(|v| v.value == "2026").unwrap();
    assert_eq!(y2026.count, 2);
    // Bool 值经 to_string 聚合：true→2，false→1
    let active = &result.facets[1];
    let t = active.values.iter().find(|v| v.value == "true").unwrap();
    assert_eq!(t.count, 2);
    let f = active.values.iter().find(|v| v.value == "false").unwrap();
    assert_eq!(f.count, 1);
}

#[tokio::test]
async fn facet_on_missing_field_yields_empty_values() {
    let fs = MemoryFacetedSearch::from_new();
    fs.create_index("docs", &json!({})).await.unwrap();
    fs.index_doc("docs", "1", &json!({"title": "rust"}))
        .await
        .unwrap();

    let query = SearchQuery::match_all();
    let facets = vec![FacetField::new("nonexistent")];
    let result = fs.faceted_search("docs", &query, &facets).await.unwrap();
    // 缺字段：不 panic，values 为空
    assert_eq!(result.facets.len(), 1);
    assert!(result.facets[0].values.is_empty());
}

#[tokio::test]
async fn facet_with_size_zero_yields_no_values() {
    let fs = MemoryFacetedSearch::from_new();
    fs.create_index("docs", &json!({})).await.unwrap();
    for i in 0..3 {
        fs.index_doc("docs", &i.to_string(), &json!({"cat": "x"}))
            .await
            .unwrap();
    }

    let query = SearchQuery::match_all();
    let facets = vec![FacetField::new("cat").with_size(0)];
    let result = fs.faceted_search("docs", &query, &facets).await.unwrap();
    // size=0：truncate(0) 后无分面值
    assert!(result.facets[0].values.is_empty());
}

#[tokio::test]
async fn faceted_search_unknown_index_returns_not_found() {
    let fs = MemoryFacetedSearch::from_new();
    let query = SearchQuery::match_all();
    let facets = vec![FacetField::new("cat")];
    let err = fs
        .faceted_search("ghost", &query, &facets)
        .await
        .unwrap_err();
    assert!(matches!(err, SearchError::NotFound(_)), "got: {:?}", err);
}

// --- BoostScorer 字段权重生效 ---

#[test]
fn boost_scorer_applies_field_weighting() {
    let doc = json!({"title": "rust rust", "body": "rust"});
    let plain = BoostScorer::new(FieldBoost::new(), Tokenizer::standard());
    // 默认权重 1.0：title 命中 2 + body 命中 1 = 3
    assert_eq!(plain.compute_score("rust", &doc), 3.0);

    let boosted = BoostScorer::new(
        FieldBoost::new().with_boost("title", 2.0),
        Tokenizer::standard(),
    );
    // title 权重 2.0：2*2 + 1*1 = 5
    assert_eq!(boosted.compute_score("rust", &doc), 5.0);

    // 多词查询按词求和：body 含 rust×1、go×2 → 1+2 = 3
    let body_only = json!({"body": "rust go go"});
    assert_eq!(plain.compute_score("rust go", &body_only), 3.0);
}

// --- to_meili_params 过滤器拼接 ---

#[test]
fn meili_params_join_string_and_typed_filters() {
    let q = SearchQuery::new("hello")
        .with_filter("status", json!("active"))
        .with_filter("year", json!(2026))
        .with_filter("pinned", json!(true));
    let params = q.to_meili_params();
    assert_eq!(params["q"], "hello");
    let filter = params["filter"].as_str().unwrap();
    // 字符串值带引号，非字符串值裸值，多条件 AND 连接
    assert!(filter.contains("status = \"active\""), "{}", filter);
    assert!(filter.contains("year = 2026"), "{}", filter);
    assert!(filter.contains("pinned = true"), "{}", filter);
    assert_eq!(filter.split(" AND ").count(), 3);
}

// --- to_es_dsl 排序 + 分页形状 ---

#[test]
fn es_dsl_includes_sort_array_and_pagination() {
    let q = SearchQuery::new("rust")
        .with_sort("ts", SortOrder::Desc)
        .with_sort("id", SortOrder::Asc)
        .with_pagination(20, 5);
    let dsl = q.to_es_dsl();
    assert_eq!(dsl["from"], 20);
    assert_eq!(dsl["size"], 5);
    let sort = dsl["sort"].as_array().unwrap();
    assert_eq!(sort.len(), 2);
    assert_eq!(sort[0]["ts"]["order"], "desc");
    assert_eq!(sort[1]["id"]["order"], "asc");
}

// --- get_all_docs 未知索引错误路径 ---

#[test]
fn get_all_docs_unknown_index_errors() {
    let mem = MemorySearch::new();
    let err = mem.get_all_docs("ghost").unwrap_err();
    assert!(matches!(err, SearchError::NotFound(_)), "got: {:?}", err);
}

// --- 分词器组合行为（lowercase 关闭 + min_length 协同）---

#[test]
fn tokenizer_standard_no_lowercase_keeps_case_and_min_length() {
    let config = TokenizerConfig::standard()
        .with_lowercase(false)
        .with_min_length(4);
    let tk = Tokenizer::new(config);
    let tokens = tk.tokenize("Hello ab WorldRust xy RustLang");
    // 不小写化：大小写原样保留；min_length=4 丢弃 <4 词
    assert_eq!(tokens, vec!["Hello", "WorldRust", "RustLang"]);
}

#[test]
fn tokenizer_keyword_respects_lowercase_flag_off() {
    let mut config = TokenizerConfig::standard().with_lowercase(false);
    config.tokenizer = TokenizerType::Keyword;
    let tk = Tokenizer::new(config);
    // Keyword 不切分且不小写化
    assert_eq!(tk.tokenize("Hello World"), vec!["Hello World"]);
}

#[test]
fn tokenize_with_freq_respects_stop_words() {
    let config = TokenizerConfig::standard().with_stop_words(vec!["the".to_string()]);
    let tk = Tokenizer::new(config);
    let freq = tk.tokenize_with_freq("the rust the rust go");
    // 停用词不进入词频
    assert_eq!(freq.get("the"), None);
    assert_eq!(freq.get("rust"), Some(&2));
    assert_eq!(freq.get("go"), Some(&1));
}
