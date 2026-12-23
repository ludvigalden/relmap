export const Notice = (props: { lang: string }) => (
    <p title="Several lines, one
        of them /*" lang="en">
        <br {...props} /> <i title="a/ /*">or</i> <i title="a/ /*">so</i>
        <b>either</b>/{`a/ /*`}
        Don't wait
    </p>
);

export const sad = `${(<b>:(</b>)} /*`;
export const glob = '/*';
export const client = () => import("@tern/api-client");
