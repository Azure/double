using Azure.Storage.Blobs;

public sealed class DocumentStore(BlobClient client)
{
    public async Task ReadAsync() => await client.DownloadContentAsync();
    public async Task RemoveAsync() => await client.DeleteIfExistsAsync();
}
