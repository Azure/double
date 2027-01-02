//! The provider's routes: each operation of the pinned `search.json` that it serves.

use azure_double_provider::routes;

routes! {
    /// A request to the search service.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum SearchRoute<'r> on Named("aiSearch") {
        #[route(POST, "/indexes", operation = "Indexes_Create")]
        CreateIndex = "indexes-create",
        #[route(GET, "/indexes", operation = "Indexes_List")]
        ListIndexes = "indexes-list",
        #[route(GET, "/indexes('{index}')", operation = "Indexes_Get")]
        GetIndex { index } = "indexes-get",
        #[route(DELETE, "/indexes('{index}')", operation = "Indexes_Delete")]
        DeleteIndex { index } = "indexes-delete",
        #[route(POST, "/indexes('{index}')/docs/search.index", operation = "Documents_Index")]
        IndexDocuments { index } = "documents-index",
        #[route(GET, "/indexes('{index}')/docs('{key}')", operation = "Documents_Get")]
        GetDocument { index, key } = "documents-get",
        #[route(GET, "/indexes('{index}')/docs/$count", operation = "Documents_Count")]
        CountDocuments { index } = "documents-count",
        #[route(POST, "/indexes('{index}')/docs/search.post.search", operation = "Documents_SearchPost")]
        Search { index } = "documents-search",
    }
}
